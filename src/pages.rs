//! Incremental decoding for the crafting category on the pinned ee172b7 SDK.
use mod_api::{ClientHost, Recipe, wire::{guest, Reader, Wire, Writer, WireError}};
use std::sync::Arc;

struct Encoded(Vec<u8>);
impl Wire for Encoded {
    const MIN: usize = 4;
    const LAYOUT_SEED: u64 = <Arc<[Recipe]> as Wire>::LAYOUT_SEED;
    fn put(&self, out: &mut Writer) {
        out.put_bytes(&self.0);
    }
    fn take(r: &mut Reader<'_>) -> Result<Self, WireError> {
        Ok(Self(r.take_bytes(r.rest().len())?.to_vec()))
    }
}

pub struct Pending {
    buf: Vec<u8>,
    offset: usize,
    count: usize,
    list: Vec<Recipe>,
    max_slice: u64,
    slices: usize,
}

impl Pending {
    pub fn start(host: &dyn ClientHost, kind: &str) -> Result<Self, WireError> {
        // Same named, signature-checked SDK import as ClientHost::recipes_of_type.
        // Keep the owned payload instead of consuming every Recipe on this tick.
        #[link(wasm_import_module = "horizon")]
        unsafe extern "C" {
            #[link_name = "Host::recipes_of_type#06a126ed8dfbaa69"]
            fn read_kind(input: *const u8, len: u32, out: *mut u8, cap: u32) -> u32;
        }
        let begin = host.millis();
        let mut args = guest::begin();
        args.put(kind);
        // SAFETY: SDK host_via supplies the argument and reply buffers for this
        // synchronous call and manages oversized replies. No pointers are retained.
        let reply = guest::host_via(|p, len, q, cap| unsafe { read_kind(p, len, q, cap) }, args);
        let copied = host.millis();
        let Encoded(buf) = reply.take()?;
        let mut r = Reader::new(&buf);
        let count = r.take_len(Recipe::MIN)?;
        let offset = buf.len() - r.rest().len();
        log::info!("JEI crafting read: {} recipes, {} bytes, host {} ms, snapshot {} ms", count, buf.len(),
            copied.saturating_sub(begin), host.millis().saturating_sub(copied));
        Ok(Self { buf, offset, count, list: Vec::new(), max_slice: 0, slices: 0 })
    }

    pub fn advance(&mut self, host: &dyn ClientHost) -> Result<Option<Arc<[Recipe]>>, WireError> {
        let begin = host.millis();
        let mut r = Reader::new(&self.buf[self.offset..]);
        for n in 0..(self.count - self.list.len()).min(256) {
            if n > 0 && n % 8 == 0 && host.millis().saturating_sub(begin) >= 4 { break; }
            self.list.push(r.take::<Recipe>()?);
        }
        self.offset = self.buf.len() - r.rest().len();
        self.slices += 1;
        self.max_slice = self.max_slice.max(host.millis().saturating_sub(begin));
        if self.list.len() < self.count { return Ok(None); }
        if !r.rest().is_empty() { return Err(WireError::Trailing); }
        let items: Arc<[Recipe]> = std::mem::take(&mut self.list).into();
        log::info!("JEI crafting ready: {} recipes, {} slices, longest {} ms", items.len(), self.slices, self.max_slice);
        Ok(Some(items))
    }
}

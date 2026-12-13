//! `LARP_ROOT_SIG_DEDUP=1` (off by default): host pipelines whose root
//! signatures serialize to the same bytes share one `ID3D12RootSignature`,
//! so a draw or dispatch moving between them sets no root signature again
//! and keeps the root arguments sent (`crate::draw`'s `Sent`); and the
//! shader-visible heaps are set from an array on the stack, not a new
//! vector each time.
//!
//! From the Atlas package's Loom C59A and C59C (GPL-3.0-or-later); its C59B
//! (only the root constants that changed) is `LARP_DRAW_DEDUP` here.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{OnceLock, RwLock};

use windows::Win32::Graphics::Direct3D12::ID3D12RootSignature;

/// Whether `LARP_ROOT_SIG_DEDUP` is on (`1` or `on`); logged once.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_ROOT_SIG_DEDUP");
        if on {
            tracing::info!(
                "LARP_ROOT_SIG_DEDUP (off by default): root signatures of the same bytes shared (Atlas Loom C59A/C59C)"
            );
        }
        on
    })
}

/// The root signatures made, by their serialized bytes.
static MADE: RwLock<Option<HashMap<Vec<u8>, ID3D12RootSignature>>> = RwLock::new(None);
/// Root signatures made, and taken again.
static COUNTS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// The root signature of `bytes`: the one made already, else `make`'s,
/// kept for the next (with the switch off, `make`'s every time).
pub(crate) fn shared(bytes: &[u8], make: impl FnOnce() -> Option<ID3D12RootSignature>) -> Option<ID3D12RootSignature> {
    if !on() {
        return make();
    }
    if let Some(root) = MADE.read().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(bytes).cloned()) {
        COUNTS[1].fetch_add(1, Relaxed);
        return Some(root);
    }
    let root = make()?;
    let mut made = MADE.write().unwrap_or_else(|e| e.into_inner());
    let map = made.get_or_insert_with(HashMap::new);
    // (Another thread's, made meanwhile, wins: one object per bytes.)
    if let Some(first) = map.get(bytes) {
        COUNTS[1].fetch_add(1, Relaxed);
        return Some(first.clone());
    }
    map.insert(bytes.to_vec(), root.clone());
    COUNTS[0].fetch_add(1, Relaxed);
    Some(root)
}

/// Called once a second: every 30 s, with the switch on and anything new,
/// an INFO line with the root signatures made and taken again so far.
pub(crate) fn report() {
    if !on() {
        return;
    }
    static LAST: std::sync::Mutex<Option<(std::time::Instant, [u64; 2])>> = std::sync::Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let (since, told) = last.get_or_insert_with(|| (std::time::Instant::now(), [0; 2]));
    if since.elapsed().as_secs() < 30 {
        return;
    }
    let now = COUNTS.each_ref().map(|c| c.load(Relaxed));
    if now != *told {
        tracing::info!("LARP_ROOT_SIG_DEDUP since the start: {} root signatures made, {} taken again", now[0], now[1]);
    }
    *last = Some((std::time::Instant::now(), now));
}

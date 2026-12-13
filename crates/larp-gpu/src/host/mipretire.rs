//! `LARP_MIP_RETIRE_ONCE=1` (off by default): the mip handles' drain (`Host::mips_send`) and the
//! texture events' (`Host::texture_send`) retire each upload buffer once, however many of their
//! uploads were cut from it (a 32 MiB arena is shared by many), counted once by its bytes; and the
//! slots that show the handles shown are gathered under one lock of the texture registry instead
//! of one lock per handle (`crate::texevents::slots_showing_batch`).
//!
//! Ported from larpcity/larp #5399 by qwe4559999 (Baichuan), GPL-3.0-or-later.

use windows::core::Interface;

use super::{FastSet, retire_all};

/// `LARP_MIP_RETIRE_ONCE=1`, read once; live (`larp_core::live`): each drain's retirement stands
/// alone.
pub(super) fn on() -> bool {
    larp_core::live::MIP_RETIRE_ONCE.on_or(on_env)
}

fn on_env() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_MIP_RETIRE_ONCE");
        if on {
            tracing::info!("perf: upload buffers of the mip and texture drains retired once, their slots gathered under one lock (LARP_MIP_RETIRE_ONCE)");
        }
        on
    })
}

/// `buffers` once each, by key, and the bytes of those kept (each counted once).
pub(super) fn unique_by<T>(buffers: impl IntoIterator<Item = T>, key: impl Fn(&T) -> usize, bytes: impl Fn(&T) -> usize) -> (Vec<T>, usize) {
    let mut seen = FastSet::default();
    let mut unique = Vec::new();
    let mut total = 0usize;
    for buffer in buffers {
        if seen.insert(key(&buffer)) {
            total = total.saturating_add(bytes(&buffer));
            unique.push(buffer);
        }
    }
    (unique, total)
}

/// Retires `buffers` until the submissions running now have finished: with the switch once each
/// (by COM pointer), counted by their bytes; else every one as before.
pub(super) fn retire_uploads(buffers: Vec<std::sync::Arc<super::uploadpool::PooledUpload>>) {
    if !on() {
        retire_all(0, buffers);
        return;
    }
    let (unique, bytes) = unique_by(
        buffers,
        |b| b.resource().as_raw() as usize,
        // SAFETY: a live buffer's description.
        |b| usize::try_from(unsafe { b.resource().GetDesc() }.Width).unwrap_or(usize::MAX),
    );
    retire_all(bytes, unique);
}

#[cfg(test)]
mod tests {
    use super::unique_by;

    #[test]
    fn each_buffer_once_and_its_bytes_once() {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        struct Buf {
            ptr: usize,
            bytes: usize,
        }
        let arena_a = Buf { ptr: 0x1000, bytes: 32 << 20 };
        let own_b = Buf { ptr: 0x2000, bytes: 12 << 20 };
        let arena_c = Buf { ptr: 0x3000, bytes: 32 << 20 };
        let (unique, bytes) = unique_by([arena_a, arena_a, own_b, arena_a, arena_c, own_b], |b| b.ptr, |b| b.bytes);
        assert_eq!(unique, vec![arena_a, own_b, arena_c]);
        assert_eq!(bytes, (32 + 12 + 32) << 20);
        let (none, zero) = unique_by(Vec::<Buf>::new(), |b| b.ptr, |b| b.bytes);
        assert!(none.is_empty() && zero == 0);
    }
}

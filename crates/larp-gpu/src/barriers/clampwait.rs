//! Three barrier pieces of 1.2's Loom that 1.4's has no counterpart for, each
//! behind its own switch (read once; the first on by default, the others off):
//!
//! - `LARP_NARROW_INDIRECT` (1.2's C24, C15 G1; `0` turns it off): the title's barriers that
//!   order execute-indirect keep their own scopes (`Read::widen` is skipped).
//!   Widened, SyncAfter COMPUTE_SHADING makes every compute dispatch after
//!   such a barrier wait for it too, though the clamp it is for runs only for
//!   some executions; the clamp then orders its own read of the record with
//!   [`Wait::ClampBefore`] (`crate::indirect`).
//! - `LARP_CLAMP_WAIT_NARROW=1` (1.2's C51C, with `LARP_NARROW_INDIRECT`):
//!   that wait names what can write the record before it (compute, copies,
//!   UAV clears) instead of all work.
//! - `LARP_SYNC_AFTER_COPY=1` (1.2's C67B, with `LARP_SYNC_AFTER_COMPUTE`): a
//!   buffered global barrier right before a dispatch whose SyncAfter is
//!   shading and copy is narrowed to compute shading and copy (the graphics
//!   side owed, as for shading alone); and the clamp's wait flushes buffered
//!   barriers as before a dispatch.

use super::{
    ACCESS_COMMON, ACCESS_COPY_DEST, ACCESS_SHADER_RESOURCE, ACCESS_UNORDERED_ACCESS, Global, SYNC_ALL, SYNC_CLEAR_UAV,
    SYNC_COMPUTE_SHADING, SYNC_COPY, Wait,
};

fn switch(name: &'static str, said: &'static str) -> bool {
    let on = std::env::var(name).is_ok_and(|v| matches!(v.trim(), "1" | "on"));
    if on {
        tracing::info!("barriers: {said} ({name}=1)");
    }
    on
}

/// `LARP_NARROW_INDIRECT` (C24): on unless `0` or `off`.
pub(crate) fn narrow_indirect() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on_by_default("LARP_NARROW_INDIRECT");
        if on {
            tracing::info!(
                "barriers: execute-indirect barriers keep their scopes; the clamp waits for its own read (LARP_NARROW_INDIRECT, on by default)"
            );
        }
        on
    })
}

/// `LARP_CLAMP_WAIT_NARROW=1` (C51C): only with [`narrow_indirect`].
fn clamp_wait_narrow() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| narrow_indirect() && switch("LARP_CLAMP_WAIT_NARROW", "the clamp's wait names what writes records"))
}

/// `LARP_SYNC_AFTER_COPY=1` (C67B).
pub(super) fn sync_after_copy() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| switch("LARP_SYNC_AFTER_COPY", "SyncAfter of shading and copy narrowed before a dispatch"))
}

/// [`Wait::ClampBefore`]'s barrier: all work before the clamp's compute read, or (C51C) the stages that
/// can write an indirect record.
pub(super) fn clamp_before() -> Global {
    if clamp_wait_narrow() {
        Global {
            sync: [SYNC_COMPUTE_SHADING | SYNC_COPY | SYNC_CLEAR_UAV, SYNC_COMPUTE_SHADING],
            access: [ACCESS_UNORDERED_ACCESS | ACCESS_COPY_DEST, ACCESS_SHADER_RESOURCE | ACCESS_UNORDERED_ACCESS],
        }
    } else {
        Global { sync: [SYNC_ALL, SYNC_COMPUTE_SHADING], access: [ACCESS_COMMON, ACCESS_COMMON] }
    }
}

/// Whether a wait of the layer's flushes buffered barriers as before a dispatch (C67B: the clamp's).
pub(super) fn before_dispatch(wait: Wait) -> bool {
    wait == Wait::ClampBefore && sync_after_copy()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clamp_wait_orders_its_compute_read() {
        let g = clamp_before();
        assert_ne!(g.sync[1] & SYNC_COMPUTE_SHADING, 0);
        assert_ne!(g.sync[0], 0);
    }
}

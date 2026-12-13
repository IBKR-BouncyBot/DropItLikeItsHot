//! Which kind of pad was used last, for the pad's button prompts: PlayStation symbols after a
//! DualSense or DualShock 4, Xbox's after any other pad (`larp_core::pad::note_pad`). The pad part
//! of larp-dilih's former `lastused.rs`; which of keyboard and pad was used last is the keyboard and
//! mouse's business (larp-frontier's rule, in `State::poll`).

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use super::{PADS, PadState};

/// Per host slot: whether the pad there is a PlayStation pad (a DualSense or DualShock 4 on
/// larp's own HID reader, or one SDL names so), set by the host's source as it reads the slot.
static SLOT_PLAYSTATION: [AtomicBool; PADS] = [const { AtomicBool::new(false) }; PADS];

/// The host's source read `slot`: a PlayStation pad there or not.
pub(super) fn note_slot(slot: usize, playstation: bool) {
    if let Some(s) = SLOT_PLAYSTATION.get(slot) {
        s.store(playstation, Relaxed);
    }
}

/// Whether the pad that was used in `pads` (the first one pressing anything, else the first one
/// there) is a PlayStation pad.
pub(super) fn playstation_used(pads: &[Option<PadState>; PADS]) -> bool {
    let slot = pads
        .iter()
        .position(|p| p.is_some_and(|p| p.pressed()))
        .or_else(|| pads.iter().position(Option::is_some));
    slot.is_some_and(|s| SLOT_PLAYSTATION[s].load(Relaxed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pad_pressing_something_decides() {
        note_slot(0, false);
        note_slot(1, true);
        let pressed = PadState { buttons: super::super::A, ..Default::default() };
        assert!(playstation_used(&[Some(PadState::default()), Some(pressed), None, None]));
        assert!(!playstation_used(&[Some(pressed), Some(PadState::default()), None, None]));
        // Nothing pressed: the first pad there.
        assert!(!playstation_used(&[Some(PadState::default()), Some(PadState::default()), None, None]));
        assert!(!playstation_used(&[None, None, None, None]));
        note_slot(1, false);
    }
}

//! `LARP_CARD_COMPARE_RUNS=1` (off by default): in the compare of host
//! copies in the card's memory, the spans of one buffer whose pieces meet
//! or touch (a piece shared at the edge of two declared spans) are compared
//! by one dispatch over their joined pieces, and their flags share slots;
//! without it each span gets its own dispatch and slots. The Atlas
//! package's Loom C69 (adapted from larpcity/larp PR #3392).

/// Whether `LARP_CARD_COMPARE_RUNS` is on (`1` or `on`); logged once.
pub(super) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_CARD_COMPARE_RUNS");
        if on {
            tracing::info!("LARP_CARD_COMPARE_RUNS (off by default): one card compare per run of meeting pieces of a buffer (Atlas C69)");
        }
        on
    })
}

/// One compare (and in-flight fetch) over consecutive pieces of one buffer:
/// the range (`CardRange`, by its index in the plan) whose buffer it is, its
/// first piece, how many, and its first flag slot.
pub(super) struct PieceRun {
    pub(super) owner: usize,
    pub(super) first: u32,
    pub(super) pieces: u32,
    pub(super) at: u32,
}

/// The flag slot of the first of `pieces` pieces from `first` of range
/// `owner`: in the last run when it is past `floor` (the runs of this
/// buffer) and the pieces meet or touch it, which it is widened over; else
/// in a new run at `*next`. `None` when the slots past `*next` would pass
/// `capacity`.
pub(super) fn plan_pieces(
    runs: &mut Vec<PieceRun>,
    floor: usize,
    owner: usize,
    first: u32,
    pieces: u32,
    next: &mut u32,
    capacity: u64,
) -> Option<u32> {
    let end = first + pieces;
    if runs.len() > floor
        && let Some(last) = runs.last_mut()
        && first <= last.first + last.pieces
    {
        let extra = end.saturating_sub(last.first + last.pieces);
        if u64::from(*next) + u64::from(extra) > capacity {
            return None;
        }
        last.pieces += extra;
        *next += extra;
        return Some(last.at + (first - last.first));
    }
    if u64::from(*next) + u64::from(pieces) > capacity {
        return None;
    }
    let at = *next;
    runs.push(PieceRun { owner, first, pieces, at });
    *next += pieces;
    Some(at)
}

#[cfg(test)]
mod tests {
    use super::plan_pieces;

    #[test]
    fn meeting_pieces_of_one_buffer_share_a_run_and_its_slots() {
        let mut runs = Vec::new();
        let mut next = 7;
        assert_eq!(plan_pieces(&mut runs, 0, 0, 1, 2, &mut next, 12), Some(7));
        assert_eq!(plan_pieces(&mut runs, 0, 1, 2, 2, &mut next, 12), Some(8));
        assert_eq!(plan_pieces(&mut runs, 0, 2, 6, 1, &mut next, 12), Some(10));
        assert_eq!(plan_pieces(&mut runs, 2, 3, 6, 1, &mut next, 12), Some(11), "another buffer: a run of its own");
        assert_eq!(plan_pieces(&mut runs, 2, 4, 6, 2, &mut next, 12), None, "past the slots");
        assert_eq!(plan_pieces(&mut runs, 2, 5, 6, 1, &mut next, 12), Some(11));
        assert_eq!(next, 12);
        let got: Vec<_> = runs.iter().map(|r| (r.owner, r.first, r.pieces, r.at)).collect();
        assert_eq!(got, [(0, 1, 3, 7), (2, 6, 1, 10), (3, 6, 1, 11)]);
    }

    /// With the floor at the end (the switch off) every span is a run of
    /// its own, as before.
    #[test]
    fn with_no_floor_each_span_is_its_own_run() {
        let mut runs = Vec::new();
        let mut next = 0;
        assert_eq!(plan_pieces(&mut runs, usize::MAX, 0, 0, 2, &mut next, 64), Some(0));
        assert_eq!(plan_pieces(&mut runs, usize::MAX, 1, 1, 2, &mut next, 64), Some(2));
        assert_eq!((runs.len(), next), (2, 4));
    }
}

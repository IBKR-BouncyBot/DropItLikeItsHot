//! The entity fire programs' list walks counted (`LARP_FIRE_WALK_COUNT=1`, off by default; read
//! once).
//!
//! With the switch, the seven fire list programs (`larp_shader::emit::fire_programs`: the fire
//! visibility buffer's resolve and classification passes, and the hair's fire volumes) count in
//! each of their walks of the fire volume list the walks begun, the rounds walked and the walks
//! on their last round before the loop limit (`lower/firecount.rs` in larp-shader) into a buffer
//! of ours in the PC's memory, bound at their root UAV `SLOT_FIRE_COUNTS`. Every 10 s of play
//! with fire on screen a line says, per frame, the walks, the rounds a walk on average and how
//! many walks the limit stopped, in all and by program and loop (`<hash>/1`, `/2`: a program's
//! loops in their order). A list that ends by itself is walked a
//! few rounds; one that does not end is walked to the limit (`LARP_FIRE_FIX`, 64 rounds) by
//! every walk.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use larp_shader::emit::{FIRE_COUNT_LOOPS, FIRE_COUNT_STRIDE, fire_programs, fire_walk_count};
use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

struct Counts {
    _buffer: ID3D12Resource,
    gpu: u64,
    data: *const u32,
}
// SAFETY: a mapped buffer that lives as long as the process; read with volatile loads.
unsafe impl Send for Counts {}
// SAFETY: as above.
unsafe impl Sync for Counts {}

/// The loops counted: [`FIRE_COUNT_LOOPS`] for each program, in their order.
fn loops() -> usize {
    fire_programs().len() * FIRE_COUNT_LOOPS as usize
}

/// The buffer's dwords: [`FIRE_COUNT_STRIDE`] for each loop (walks, rounds, walks at the limit,
/// one unused).
fn dwords() -> usize {
    loops() * FIRE_COUNT_STRIDE as usize
}

fn counts() -> Option<&'static Counts> {
    static MADE: OnceLock<Option<Counts>> = OnceLock::new();
    MADE.get_or_init(|| {
        if !fire_walk_count() {
            return None;
        }
        let host = crate::host::host()?;
        let bytes = dwords() * 4;
        let (buffer, data) = host.shared_buffer(crate::hostmem::Pool::Diagnostics, bytes as u64)?;
        // SAFETY: the mapping of a buffer of that many bytes.
        unsafe { std::ptr::write_bytes(data, 0, bytes) };
        // SAFETY: a live buffer.
        let gpu = unsafe { buffer.GetGPUVirtualAddress() };
        tracing::info!(
            "fire walk count on (LARP_FIRE_WALK_COUNT=1): the entity fire programs' walks of the fire volume list \
             counted; a line every 10 s while they run"
        );
        Some(Counts { _buffer: buffer, gpu, data: data.cast() })
    })
    .as_ref()
}

/// The counts' address for a program's root UAV; `None` (the dispatch is dropped) when the
/// buffer could not be made.
pub(crate) fn gpu() -> Option<u64> {
    counts().map(|c| c.gpu)
}

/// One loop's counts gained since the last line: walks begun, rounds, walks at the limit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Gained {
    walks: u64,
    rounds: u64,
    at_limit: u64,
}

/// The line's text for the loops' gains over `frames` frames (each loop by its program's hash
/// and its place among the program's walks, `names`); `None` when no walk ran. Pure, for
/// testing.
fn line(names: &[String], gained: &[Gained], frames: u64) -> Option<String> {
    let all = gained.iter().fold(Gained::default(), |a, g| Gained {
        walks: a.walks + g.walks,
        rounds: a.rounds + g.rounds,
        at_limit: a.at_limit + g.at_limit,
    });
    if all.walks == 0 && all.rounds == 0 {
        return None;
    }
    let frames = frames.max(1) as f64;
    let per_walk = |g: &Gained| if g.walks == 0 { 0.0 } else { g.rounds as f64 / g.walks as f64 };
    let share = |g: &Gained| if g.walks == 0 { 0.0 } else { 100.0 * g.at_limit as f64 / g.walks as f64 };
    let programs: Vec<String> = names
        .iter()
        .zip(gained)
        .filter(|(_, g)| g.walks > 0 || g.rounds > 0)
        .map(|(h, g)| format!("{h} {:.0} walks, {:.1} rounds a walk, {:.0} % at the limit", g.walks as f64 / frames, per_walk(g), share(g)))
        .collect();
    Some(format!(
        "fire walks a frame (LARP_FIRE_WALK_COUNT): {:.0} walks, {:.1} rounds a walk on average, {:.0} % stopped at the \
         loop limit ({:.0} walks a frame); by program and walk: {}",
        all.walks as f64 / frames,
        per_walk(&all),
        share(&all),
        all.at_limit as f64 / frames,
        programs.join("; ")
    ))
}

/// Each loop's name in the line: its program's hash and its place among the program's walks
/// (`2e92491c2ae5472b/1`, `/2`).
fn names() -> Vec<String> {
    fire_programs()
        .iter()
        .flat_map(|h| (1..=FIRE_COUNT_LOOPS).map(move |k| format!("{h:016x}/{k}")))
        .collect()
}

/// The last line's time and frame, and each dword's value then.
type Last = Option<(std::time::Instant, u64, Vec<u32>)>;

/// Counts a presented frame; every 10 s, the line (none while no fire list program ran).
pub(crate) fn presented() {
    static FRAMES: AtomicU64 = AtomicU64::new(0);
    static LAST: Mutex<Last> = Mutex::new(None);
    let Some(c) = counts() else { return };
    let frames = FRAMES.fetch_add(1, Relaxed) + 1;
    let now = std::time::Instant::now();
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let n = dwords();
    // SAFETY: the mapping holds `n` dwords; the card adds to them meanwhile.
    let values: Vec<u32> = (0..n).map(|k| unsafe { c.data.add(k).read_volatile() }).collect();
    let Some((since, at_frame, before)) = last.as_ref() else {
        *last = Some((now, frames, values));
        return;
    };
    if now.duration_since(*since).as_secs_f32() < 10.0 {
        return;
    }
    let stride = FIRE_COUNT_STRIDE as usize;
    let gain = |k: usize| u64::from(values[k].wrapping_sub(before[k]));
    let gained: Vec<Gained> = (0..loops())
        .map(|l| Gained { walks: gain(l * stride), rounds: gain(l * stride + 1), at_limit: gain(l * stride + 2) })
        .collect();
    if let Some(text) = line(&names(), &gained, frames - *at_frame) {
        tracing::info!("{text}");
    }
    *last = Some((now, frames, values));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_says_rounds_a_walk_and_the_share_at_the_limit() {
        let hashes = ["2e92491c2ae5472b/1", "f8b9b39e20d59780/1", "e99d19aac5b0bcb4/2"].map(str::to_owned);
        // 10 frames: the first program walked 1000 lists 64 rounds each, all at the limit; the
        // second 3000 lists of 2 rounds; the third nothing
        let gained = [
            Gained { walks: 1000, rounds: 64_000, at_limit: 1000 },
            Gained { walks: 3000, rounds: 6000, at_limit: 0 },
            Gained::default(),
        ];
        let text = line(&hashes, &gained, 10).expect("walks ran");
        assert!(text.contains("400 walks, 17.5 rounds a walk on average, 25 % stopped at the loop limit (100 walks a frame)"), "{text}");
        assert!(text.contains("2e92491c2ae5472b/1 100 walks, 64.0 rounds a walk, 100 % at the limit"), "{text}");
        assert!(text.contains("f8b9b39e20d59780/1 300 walks, 2.0 rounds a walk, 0 % at the limit"), "{text}");
        assert!(!text.contains("e99d19aac5b0bcb4"), "{text}");
        assert_eq!(line(&hashes, &[Gained::default(); 3], 10), None);
    }

    #[test]
    fn each_program_has_its_loops_in_order() {
        let n = names();
        assert_eq!(n.len(), loops());
        assert_eq!(n[0], format!("{:016x}/1", fire_programs()[0]));
        assert_eq!(n[1], format!("{:016x}/2", fire_programs()[0]));
        assert_eq!(dwords(), n.len() * FIRE_COUNT_STRIDE as usize);
    }
}

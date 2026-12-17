//! `LARP_DRAW_STATS=1` (off): the host command stream's state switches, counted
//! where binds are recorded and said every 300 presented frames (`draw stats:`),
//! per frame: draws by pass kind, dispatches, indirect executions, pipeline /
//! root signature / view heap / render target sets, and runs of draws the host
//! list gave one pipeline in a row, by length: what reordering draws could
//! remove.
//!
//! A title indirect execution counts as one draw (its count is on the card).
//! A run still open when its title list's state is dropped is not counted.
//! Nothing changes with it off but one load per bind.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| dilih_core::switch::on("LARP_DRAW_STATS"))
}

/// Pass kinds of a graphics pipeline ([`kind`]): no colour writes, a writing
/// depth test of LESS(_EQUAL) or GREATER(_EQUAL), no stencil writes and no
/// depth bounds test: the depth left is the min (max) of what is drawn,
/// whatever the order ...
pub(crate) const DEPTH_FREE: u8 = 0;
/// ... other pipelines with no colour writes ...
pub(crate) const DEPTH_OTHER: u8 = 1;
/// ... colour with no blend or logic op and a depth test ...
pub(crate) const OPAQUE: u8 = 2;
/// ... and the rest (blended, no depth test).
pub(crate) const OTHER: u8 = 3;
const KINDS: usize = 4;
const KIND_NAMES: [&str; KINDS] = ["depth_free", "depth_other", "opaque", "blend_other"];

/// The pass kind of a graphics pipeline from its title state. Pixel-shader
/// stores are not looked at: a reorder needs that check besides this.
pub(crate) fn kind(blend: &D3D12_BLEND_DESC, targets: u32, depth: &D3D12_DEPTH_STENCIL_DESC, bounds: bool) -> u8 {
    let rt = |i: usize| &blend.RenderTarget[if blend.IndependentBlendEnable.as_bool() { i } else { 0 }];
    let writing = (0..targets.min(8) as usize).filter(|&i| rt(i).RenderTargetWriteMask != 0);
    let mut colour = false;
    let mut blended = false;
    for i in writing {
        colour = true;
        blended |= rt(i).BlendEnable.as_bool() || rt(i).LogicOpEnable.as_bool();
    }
    let test = depth.DepthEnable.as_bool();
    if !colour {
        let min_max = matches!(
            depth.DepthFunc,
            D3D12_COMPARISON_FUNC_LESS
                | D3D12_COMPARISON_FUNC_LESS_EQUAL
                | D3D12_COMPARISON_FUNC_GREATER
                | D3D12_COMPARISON_FUNC_GREATER_EQUAL
        );
        let stencil_writes = depth.StencilEnable.as_bool() && depth.StencilWriteMask != 0;
        if test && min_max && depth.DepthWriteMask == D3D12_DEPTH_WRITE_MASK_ALL && !stencil_writes && !bounds {
            DEPTH_FREE
        } else {
            DEPTH_OTHER
        }
    } else if !blended && test {
        OPAQUE
    } else {
        OTHER
    }
}

/// Run lengths: 1, 2, 3-4, 5-8, 9-16, 17-32, 33-64, 65+.
const BUCKETS: usize = 8;
const BUCKET_NAMES: [&str; BUCKETS] = ["1", "2", "3-4", "5-8", "9-16", "17-32", "33-64", "65+"];
fn bucket(len: u32) -> usize {
    ((u32::BITS - len.saturating_sub(1).leading_zeros()) as usize).min(BUCKETS - 1)
}

static DRAWS: [AtomicU64; KINDS] = [const { AtomicU64::new(0) }; KINDS];
/// Graphics pipeline sets, by the kind of the pipeline set.
static SETS: [AtomicU64; KINDS] = [const { AtomicU64::new(0) }; KINDS];
static RUNS: [[AtomicU64; BUCKETS]; KINDS] = [const { [const { AtomicU64::new(0) }; BUCKETS] }; KINDS];

pub(crate) const DISPATCHES: usize = 0;
pub(crate) const COMPUTE_SETS: usize = 1;
/// A graphics pipeline set again with no other graphics pipeline drawn since
/// (a dispatch, clamp or list cut between).
pub(crate) const SAME_AGAIN: usize = 2;
pub(crate) const ROOT_SETS_GRAPHICS: usize = 3;
pub(crate) const ROOT_SETS_COMPUTE: usize = 4;
pub(crate) const HEAP_SETS: usize = 5;
pub(crate) const TARGET_SETS: usize = 6;
/// Target sets that bound other targets than the list had.
pub(crate) const TARGET_CHANGES: usize = 7;
pub(crate) const INDIRECT: usize = 8;
const N: usize = 9;
static COUNTS: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];

#[inline]
pub(crate) fn add(what: usize) {
    if on() {
        COUNTS[what].fetch_add(1, Relaxed);
    }
}

/// A title list's open run: draws in a row with one host pipeline.
#[derive(Default)]
pub(crate) struct Run {
    kind: u8,
    len: u32,
    last_graphics: usize,
}

impl Run {
    fn end(&mut self) {
        if self.len > 0 {
            RUNS[usize::from(self.kind)][bucket(self.len)].fetch_add(1, Relaxed);
            self.len = 0;
        }
    }
}

/// A draw (`compute` false) or dispatch bound; `changed`: its pipeline was set on the host list.
#[inline]
pub(crate) fn bound(run: &mut Run, p: &crate::pipeline::host::HostPipeline, compute: bool, changed: bool) {
    if !on() {
        return;
    }
    if compute {
        COUNTS[DISPATCHES].fetch_add(1, Relaxed);
        if changed {
            COUNTS[COMPUTE_SETS].fetch_add(1, Relaxed);
            run.end();
        }
        return;
    }
    let k = p.kind.min(OTHER);
    DRAWS[usize::from(k)].fetch_add(1, Relaxed);
    let pso = p.pso.as_raw() as usize;
    if changed {
        SETS[usize::from(k)].fetch_add(1, Relaxed);
        if pso == run.last_graphics {
            COUNTS[SAME_AGAIN].fetch_add(1, Relaxed);
        }
    }
    if changed || run.len == 0 {
        run.end();
        run.kind = k;
    }
    run.len += 1;
    run.last_graphics = pso;
}

/// Once per presented frame: every 300, the line.
pub(crate) fn presented() {
    static FRAMES: AtomicU64 = AtomicU64::new(0);
    if !on() || FRAMES.fetch_add(1, Relaxed) + 1 < 300 {
        return;
    }
    let frames = FRAMES.swap(0, Relaxed).max(1) as f64;
    let take = |c: &AtomicU64| c.swap(0, Relaxed) as f64 / frames;
    let c: Vec<f64> = COUNTS.iter().map(take).collect();
    let draws: Vec<f64> = DRAWS.iter().map(take).collect();
    let sets: Vec<f64> = SETS.iter().map(take).collect();
    let by_kind = |v: &[f64]| (0..KINDS).map(|k| format!("{} {:.0}", KIND_NAMES[k], v[k])).collect::<Vec<_>>().join(", ");
    let runs: Vec<String> = (0..KINDS)
        .map(|k| {
            let r: Vec<f64> = RUNS[k].iter().map(take).collect();
            let total: f64 = r.iter().sum();
            let hist = (0..BUCKETS).map(|b| format!("{} {:.0}", BUCKET_NAMES[b], r[b])).collect::<Vec<_>>().join(" ");
            format!("{} {:.0} runs, {:.1} draws/run [{hist}]", KIND_NAMES[k], total, draws[k] / total.max(1.0))
        })
        .collect();
    tracing::info!(
        frames = frames as u64,
        "draw stats: per frame draws {:.0} [{}], dispatches {:.0}, indirect executions {:.0}; graphics pipeline sets {:.0} \
         [{}], same pipeline set again {:.0}, compute pipeline sets {:.0}; root sets graphics {:.0} compute {:.0}; heap \
         sets {:.1}; target sets {:.0} (changed {:.0}); same-pipeline runs: {}",
        draws.iter().sum::<f64>(),
        by_kind(&draws),
        c[DISPATCHES],
        c[INDIRECT],
        sets.iter().sum::<f64>(),
        by_kind(&sets),
        c[SAME_AGAIN],
        c[COMPUTE_SETS],
        c[ROOT_SETS_GRAPHICS],
        c[ROOT_SETS_COMPUTE],
        c[HEAP_SETS],
        c[TARGET_SETS],
        c[TARGET_CHANGES],
        runs.join("; "),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn depth(func: D3D12_COMPARISON_FUNC) -> D3D12_DEPTH_STENCIL_DESC {
        D3D12_DEPTH_STENCIL_DESC {
            DepthEnable: true.into(),
            DepthWriteMask: D3D12_DEPTH_WRITE_MASK_ALL,
            DepthFunc: func,
            ..Default::default()
        }
    }

    #[test]
    fn kinds() {
        let mut blend = D3D12_BLEND_DESC::default();
        blend.RenderTarget[0].RenderTargetWriteMask = 0xf;
        assert_eq!(kind(&blend, 0, &depth(D3D12_COMPARISON_FUNC_GREATER), false), DEPTH_FREE);
        assert_eq!(kind(&blend, 0, &depth(D3D12_COMPARISON_FUNC_LESS_EQUAL), false), DEPTH_FREE);
        assert_eq!(kind(&blend, 0, &depth(D3D12_COMPARISON_FUNC_LESS), true), DEPTH_OTHER);
        assert_eq!(kind(&blend, 0, &depth(D3D12_COMPARISON_FUNC_ALWAYS), false), DEPTH_OTHER);
        let mut stencil = depth(D3D12_COMPARISON_FUNC_LESS);
        stencil.StencilEnable = true.into();
        stencil.StencilWriteMask = 0xff;
        assert_eq!(kind(&blend, 0, &stencil, false), DEPTH_OTHER);
        assert_eq!(kind(&blend, 2, &depth(D3D12_COMPARISON_FUNC_EQUAL), false), OPAQUE);
        assert_eq!(kind(&blend, 1, &D3D12_DEPTH_STENCIL_DESC::default(), false), OTHER);
        blend.RenderTarget[0].BlendEnable = true.into();
        assert_eq!(kind(&blend, 1, &depth(D3D12_COMPARISON_FUNC_LESS), false), OTHER);
        // Targets bound but none written: depth only.
        blend.RenderTarget[0].RenderTargetWriteMask = 0;
        assert_eq!(kind(&blend, 1, &depth(D3D12_COMPARISON_FUNC_LESS), false), DEPTH_FREE);
    }

    #[test]
    fn buckets() {
        let got: Vec<usize> = [1, 2, 3, 4, 5, 8, 9, 16, 17, 64, 65, 9000].map(bucket).to_vec();
        assert_eq!(got, [0, 1, 2, 2, 3, 3, 4, 4, 5, 6, 7, 7]);
    }
}

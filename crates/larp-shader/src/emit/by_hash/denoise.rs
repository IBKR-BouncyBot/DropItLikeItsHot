// The denoise table (`LARP_OWN_DENOISER`): data only. Which of the title's programs are stages of
// a ray-tracing denoiser of its own, what is asked of each while the layer's denoiser stands in
// for it, and where in the program's view tables the images are that the layer's passes read and
// write. Not part of the translator's identity (`crate::sources`), and not read by the translator:
// `larp-gpu`'s `denoise` module includes this file (its `denoise/table.rs` has the types and says
// what each field means), so translations kept on disk stay good. The translator's part for a
// `PassThrough` or `RunOursAfter` row is its own lever, `LARP_RR_RT_BLEND=0` (`by_hash::rr_rt_blend`:
// this frame only, no neighbours), set beside the switch by whoever wants the title's passes out of
// the way; a test of `larp-gpu` holds the lever's programs and these rows together.
//
// Version 1: the opaque reflections' chain as it runs with global illumination at medium. The
// other builds of these stages (other quality levels, glass, water) have no row: there the
// title's own denoiser runs as before.
//
// The names are ours. A view is found at its place, `At(root parameter, table entry)`, or, where
// no run has confirmed a place yet, as the `Only` view of its kind among the program's: a texture
// under unordered access or not, of one of the DXGI formats listed and of the size named. Formats:
// 26 R11G11B10_FLOAT, 10 R16G16B16A16_FLOAT, 42 R32_UINT (the title's packed light, written only
// in that packing).
&[
    Denoise {
        hash: 0x6338_1c32_50b2_87fa,
        name: "reflections: spatial filter (standard)",
        effect: Effect::Reflections,
        stage: Stage::Spatial,
        action: Action::PassThrough,
        views: &[View { role: Role::NoisyRadiance, place: Place::Only, uav: false, formats: &[26, 10], size: Size::Half }],
    },
    Denoise {
        hash: 0xff6f_df23_ce0b_9048,
        name: "reflections: spatial filter",
        effect: Effect::Reflections,
        stage: Stage::Spatial,
        action: Action::PassThrough,
        views: &[View { role: Role::NoisyRadiance, place: Place::Only, uav: false, formats: &[26, 10], size: Size::Half }],
    },
    Denoise {
        hash: 0x7188_3e40_620a_567a,
        name: "reflections: temporal resolve",
        effect: Effect::Reflections,
        stage: Stage::Temporal,
        action: Action::RunOursAfter,
        views: &[View { role: Role::Output, place: Place::Only, uav: true, formats: &[26, 42], size: Size::Render }],
    },
]

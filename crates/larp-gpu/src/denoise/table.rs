//! The denoise table's types and its reading: which title programs are stages of a denoiser of
//! the title's own, and where their images are. The rows are data
//! (`larp-shader/src/emit/by_hash/denoise.rs`); nothing here touches the card.

/// What a denoiser cleans.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Effect {
    /// The opaque surfaces' ray-traced reflections.
    Reflections,
}

/// A program's part in its effect's chain.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Stage {
    /// Spreads a texel's value over its neighbours.
    Spatial,
    /// Blends the frame with the history.
    Temporal,
}

/// What is asked of a program while the layer's denoiser stands in for its effect's.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Action {
    /// It runs as the title's; with the translator's lever beside the switch (`LARP_RR_RT_BLEND=0`)
    /// it passes this frame's values through: no history, no neighbours. Either way its outputs
    /// keep the title's formats. The layer notes the images its row names at each dispatch.
    PassThrough,
    /// The last program of the chain: as [`Action::PassThrough`], and the layer's passes are
    /// recorded right after each of its dispatches.
    RunOursAfter,
}

/// What an image is to the layer's passes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Role {
    /// The traced light before any filter, a texel a ray.
    NoisyRadiance,
    /// The image the title's later passes read the cleaned light from.
    Output,
}

/// An image's size.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Size {
    /// The size the scene is rendered at (the G-buffer's).
    Render,
    /// Half of it each way, rounded either way.
    Half,
}

/// Where in a program's view tables an image is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Place {
    /// Root parameter and table entry (32-byte view slots).
    #[cfg_attr(not(test), allow(dead_code))] // (no row has a confirmed place yet)
    At(u8, u32),
    /// The only view of the kind, formats and size among the program's.
    Only,
}

/// One image of a program.
#[derive(Clone, Copy, Debug)]
pub(crate) struct View {
    pub role: Role,
    pub place: Place,
    /// Bound for unordered access (else as a shader resource).
    pub uav: bool,
    /// The DXGI formats the image may have (a typeless one counts as its typed twin).
    pub formats: &'static [u32],
    pub size: Size,
}

/// One program.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Denoise {
    /// The first 8 bytes of the BLAKE3 of the program's container, as the logs name it.
    pub hash: u64,
    /// Ours, for the logs.
    pub name: &'static str,
    pub effect: Effect,
    pub stage: Stage,
    pub action: Action,
    pub views: &'static [View],
}

/// The table.
pub(crate) const TABLE: &[Denoise] = include!("../../../larp-shader/src/emit/by_hash/denoise.rs");

/// The row of the program the logs name `hash` (16 hex digits).
pub(crate) fn row(hash: &str) -> Option<&'static Denoise> {
    let hash = u64::from_str_radix(hash, 16).ok()?;
    TABLE.iter().find(|d| d.hash == hash)
}

impl Denoise {
    pub(crate) fn view(&self, role: Role) -> Option<&'static View> {
        self.views.iter().find(|v| v.role == role)
    }
}

/// A texture one of a program's tables names, as a dispatch found it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Seen {
    pub slot: u8,
    pub entry: u32,
    pub uav: bool,
    /// The texture's DXGI format.
    pub format: u32,
    pub size: [u32; 2],
    /// The title's resource.
    pub resource: usize,
}

/// Why a view was not found. All but [`Miss::NoRender`] say the table does not fit the program
/// as it runs: the row's effect is then left to the title for the rest of the run.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Miss {
    /// No render size is known this frame (no G-buffer bound lately): nothing wrong with the
    /// table, the frame is left as it is.
    NoRender,
    /// No texture at the place, or none of the kind.
    NotThere,
    /// The place's texture is bound the other way (unordered access or not).
    Kind,
    /// Its format is not one the row lists.
    Format(u32),
    /// Its size is not the one the row names.
    Size([u32; 2]),
    /// More than one view of the kind, formats and size: the place must be named.
    Ambiguous(usize),
}

impl std::fmt::Display for Miss {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Miss::NoRender => write!(f, "no render size known this frame"),
            Miss::NotThere => write!(f, "no such view among the program's"),
            Miss::Kind => write!(f, "the view at its place is bound the other way (unordered access or not)"),
            Miss::Format(format) => write!(f, "the view's format {format} is not one the table lists"),
            Miss::Size(size) => write!(f, "the view's size {}x{} is not the one the table names", size[0], size[1]),
            Miss::Ambiguous(n) => write!(f, "{n} views fit: its place must be named (LARP_OWN_DENOISER_VIEWS)"),
        }
    }
}

/// A typeless format's typed twin among those the table names; others as they are.
pub(crate) fn typed(format: u32) -> u32 {
    match format {
        9 => 10,  // R16G16B16A16_TYPELESS
        39 => 42, // R32_TYPELESS (read as the packed light's R32_UINT)
        other => other,
    }
}

/// Whether `size` is `wanted` of a scene rendered at `render`.
fn sized(size: [u32; 2], wanted: Size, render: [u32; 2]) -> bool {
    match wanted {
        Size::Render => size == render,
        Size::Half => (0..2).all(|i| size[i] == render[i] / 2 || size[i] == render[i].div_ceil(2)),
    }
}

/// The texture of `seen` that is `view`, for a scene rendered at one of `renders` (the sizes of
/// the G-buffers bound lately): the index in `seen` and the render size it fits. `at`: a place
/// that stands in for the row's (`LARP_OWN_DENOISER_VIEWS`).
pub(crate) fn find(view: &View, at: Option<(u8, u32)>, seen: &[Seen], renders: &[[u32; 2]]) -> Result<(usize, [u32; 2]), Miss> {
    if renders.is_empty() {
        return Err(Miss::NoRender);
    }
    let fits = |s: &Seen| renders.iter().copied().find(|&r| sized(s.size, view.size, r));
    let place = at.or(match view.place {
        Place::At(slot, entry) => Some((slot, entry)),
        Place::Only => None,
    });
    match place {
        Some((slot, entry)) => {
            let there = || seen.iter().enumerate().filter(move |(_, s)| s.slot == slot && s.entry == entry);
            let (i, s) = there().find(|(_, s)| s.uav == view.uav).ok_or(if there().next().is_some() { Miss::Kind } else { Miss::NotThere })?;
            if !view.formats.contains(&typed(s.format)) {
                return Err(Miss::Format(s.format));
            }
            fits(s).map(|render| (i, render)).ok_or(Miss::Size(s.size))
        }
        None => {
            // (One texture under two entries is one candidate.)
            let mut found: Vec<(usize, [u32; 2])> = Vec::new();
            for (i, s) in seen.iter().enumerate() {
                if s.uav == view.uav
                    && view.formats.contains(&typed(s.format))
                    && let Some(render) = fits(s)
                    && !found.iter().any(|&(j, _)| seen[j].resource == s.resource)
                {
                    found.push((i, render));
                }
            }
            match found.len() {
                0 => Err(Miss::NotThere),
                1 => Ok(found[0]),
                n => Err(Miss::Ambiguous(n)),
            }
        }
    }
}

/// `LARP_OWN_DENOISER_VIEWS=noisy=<slot>/<entry>,output=<slot>/<entry>`: places that stand in
/// for the table's, by role; a part not understood is left out. Pure, for testing.
pub(crate) fn parse_places(text: Option<&str>) -> Vec<(Role, (u8, u32))> {
    let mut places = Vec::new();
    for part in text.unwrap_or_default().split(',') {
        let Some((name, at)) = part.split_once('=') else { continue };
        let Some((slot, entry)) = at.split_once('/') else { continue };
        let (Ok(slot), Ok(entry)) = (slot.trim().parse::<u8>(), entry.trim().parse::<u32>()) else { continue };
        let role = match name.trim().to_ascii_lowercase().as_str() {
            "noisy" => Role::NoisyRadiance,
            "output" => Role::Output,
            _ => continue,
        };
        places.retain(|(r, _)| *r != role);
        places.push((role, (slot, entry)));
    }
    places
}

#[cfg(test)]
mod tests {
    use super::*;

    const RENDER: [u32; 2] = [1712, 960];

    fn seen(slot: u8, entry: u32, uav: bool, format: u32, size: [u32; 2]) -> Seen {
        Seen { slot, entry, uav, format, size, resource: (usize::from(slot) << 16) | entry as usize }
    }

    fn output() -> &'static View {
        row("71883e40620a567a").and_then(|d| d.view(Role::Output)).expect("the resolve's output")
    }

    #[test]
    fn the_table_is_the_opaque_reflection_chain() {
        // Every row a program of its own, with the views its action needs.
        for (i, d) in TABLE.iter().enumerate() {
            assert!(TABLE[..i].iter().all(|o| o.hash != d.hash), "{:016x} twice", d.hash);
            assert!(!d.name.is_empty());
            assert_eq!(row(&format!("{:016x}", d.hash)).map(|r| r.hash), Some(d.hash));
            for v in d.views {
                assert!(!v.formats.is_empty(), "{}: a view without formats", d.name);
            }
            match (d.stage, d.action) {
                (Stage::Temporal, Action::RunOursAfter) => {
                    let out = d.view(Role::Output).expect("the last stage names the output");
                    assert!(out.uav && out.size == Size::Render);
                    // Written only as R11G11B10_FLOAT or as the packed light.
                    assert!(out.formats.iter().all(|f| matches!(f, 26 | 42)));
                }
                (Stage::Spatial, Action::PassThrough) => {
                    let noisy = d.view(Role::NoisyRadiance).expect("a filter names what it filters");
                    assert!(!noisy.uav && noisy.size == Size::Half);
                }
                other => panic!("{}: {other:?} is not a row version 1 runs", d.name),
            }
        }
        // One chain end an effect.
        assert_eq!(TABLE.iter().filter(|d| d.effect == Effect::Reflections && d.action == Action::RunOursAfter).count(), 1);
        assert!(row("34992f2b65a789a5").is_none(), "glass is not version 1's");
        assert!(row("not a hash").is_none());
    }

    /// The translator's pass-through lever (`LARP_RR_RT_BLEND=0`) acts on three programs
    /// (`larp-shader` `by_hash.rs`: `RT_OPAQUE_TEMPORAL_RESOLVE`, `RT_OPAQUE_SPATIAL_FILTER_STD`,
    /// `RT_OPAQUE_SPATIAL_FILTER`): the rows that ask for it are those three.
    #[test]
    fn the_rows_are_the_programs_the_translators_lever_passes_through() {
        let mut rows: Vec<u64> = TABLE.iter().map(|d| d.hash).collect();
        rows.sort_unstable();
        assert_eq!(rows, [0x6338_1c32_50b2_87fa, 0x7188_3e40_620a_567a, 0xff6f_df23_ce0b_9048]);
        let source = include_str!("../../../larp-shader/src/emit/by_hash.rs").replace('_', "");
        for hash in rows {
            assert!(source.contains(&format!("0x{hash:016x}")), "{hash:016x} is not one of the lever's programs");
        }
    }

    #[test]
    fn the_only_view_of_its_kind_is_found() {
        let views = [
            seen(0, 3, false, 26, RENDER),     // a shader resource of the same format: not it
            seen(1, 4, true, 26, [856, 480]),  // unordered access at half size: not it
            seen(1, 7, true, 26, RENDER),      // the output
            seen(1, 9, true, 10, RENDER),      // another format
            seen(1, 11, true, 41, RENDER),     // R32_FLOAT: not the packed light
        ];
        assert_eq!(find(output(), None, &views, &[RENDER]), Ok((2, RENDER)));
        // The typeless twin of the packed light counts.
        let packed = [seen(1, 7, true, 39, RENDER)];
        assert_eq!(find(output(), None, &packed, &[RENDER]), Ok((0, RENDER)));
        // The same texture under two entries is one view.
        let mut twice = [seen(1, 7, true, 26, RENDER), seen(2, 0, true, 26, RENDER)];
        twice[1].resource = twice[0].resource;
        assert_eq!(find(output(), None, &twice, &[RENDER]), Ok((0, RENDER)));
        // Of several G-buffer sizes, the one the view has.
        assert_eq!(find(output(), None, &views, &[[512, 512], RENDER]), Ok((2, RENDER)));
    }

    #[test]
    fn what_does_not_fit_is_a_miss() {
        let out = output();
        assert_eq!(find(out, None, &[], &[RENDER]), Err(Miss::NotThere));
        assert_eq!(find(out, None, &[seen(1, 7, true, 26, RENDER)], &[]), Err(Miss::NoRender));
        // Two candidates: no guess.
        let two = [seen(1, 7, true, 26, RENDER), seen(1, 8, true, 42, RENDER)];
        assert_eq!(find(out, None, &two, &[RENDER]), Err(Miss::Ambiguous(2)));
        // A named place settles it, and is checked as strictly.
        assert_eq!(find(out, Some((1, 8)), &two, &[RENDER]), Ok((1, RENDER)));
        assert_eq!(find(out, Some((3, 0)), &two, &[RENDER]), Err(Miss::NotThere));
        assert_eq!(find(out, Some((1, 7)), &[seen(1, 7, false, 26, RENDER)], &[RENDER]), Err(Miss::Kind));
        assert_eq!(find(out, Some((1, 7)), &[seen(1, 7, true, 10, RENDER)], &[RENDER]), Err(Miss::Format(10)));
        assert_eq!(find(out, Some((1, 7)), &[seen(1, 7, true, 26, [856, 480])], &[RENDER]), Err(Miss::Size([856, 480])));
        // A row's own place reads as a named one.
        let at = View { place: Place::At(1, 7), ..*out };
        assert_eq!(find(&at, None, &two, &[RENDER]), Ok((0, RENDER)));
        assert_eq!(find(&at, Some((1, 8)), &two, &[RENDER]), Ok((1, RENDER)));
    }

    #[test]
    fn half_size_rounds_either_way() {
        let noisy = row("63381c3250b287fa").and_then(|d| d.view(Role::NoisyRadiance)).expect("the filter's input");
        let odd = [1707, 961];
        for size in [[853, 480], [854, 481], [853, 481]] {
            assert_eq!(find(noisy, None, &[seen(0, 2, false, 26, size)], &[odd]), Ok((0, odd)));
        }
        assert_eq!(find(noisy, None, &[seen(0, 2, false, 26, odd)], &[odd]), Err(Miss::NotThere));
        assert_eq!(find(noisy, Some((0, 2)), &[seen(0, 2, false, 26, odd)], &[odd]), Err(Miss::Size(odd)));
    }

    #[test]
    fn places_by_role() {
        assert!(parse_places(None).is_empty());
        let p = parse_places(Some("output=1/7, noisy = 0/12,bogus,depth=1/2,output=x/1"));
        assert_eq!(p, [(Role::Output, (1, 7)), (Role::NoisyRadiance, (0, 12))]);
        // The last word on a role wins.
        assert_eq!(parse_places(Some("output=1/7,output=2/3")), [(Role::Output, (2, 3))]);
    }

    #[test]
    fn misses_read_in_plain_words() {
        assert!(Miss::Ambiguous(2).to_string().contains("LARP_OWN_DENOISER_VIEWS"));
        assert!(Miss::Format(10).to_string().contains("10"));
        assert!(Miss::Size([8, 4]).to_string().contains("8x4"));
    }
}

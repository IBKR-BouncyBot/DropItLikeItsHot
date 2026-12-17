//! `LARP_LAMP_SHADOW_FIX` (on unless `=0`): the ray-traced local (lamp) shadows' replacements in their `.lamp`
//! variants (`<hash>.compute.lamp.hlsl` in the local shaders' `replace-lamp` folder, which is not in
//! this repository: `LARP_SHADERS_DIR` names it; without it, or without the folder, these tests pass
//! without reading anything). From zeldapkmn/larp-RT (60d5d4a16, GPL-3.0-or-later): its
//! `apps/larp/tests/local_shadow_records.rs` and the replacement tests of its `tests/shadow_atlas.rs`,
//! made to read the variants.
//!
//! - The atlas byte is `round(63 v) << 2 | min(class, 3)`: the value itself above the class, no
//!   square root in a store and no square after a read (`LARP_SHADOW_ATLAS_LAYOUT`'s variants keep
//!   the square root: the lighting then shows sqrt(v), a pixel 5% lit as 22%).
//! - The two denoise programs store the mean of the nine values (the console stores their sum).
//! - The four trace programs that append to shared lists count a reservation's slots on one ballot:
//!   with a second ballot of the same predicate after the branch that holds the add, dxc at `-O3`
//!   copies that ballot into both arms, the arm without the first lane counts one lane too few, two
//!   lanes store one slot, and the last slot the wave reserved keeps an older frame's entry
//!   (larpcity/larp #3958: every second 8-pixel column of a soft lamp shadow stays as the rays made it).

use std::path::PathBuf;

/// The variant of program `hash`, or `None` where the folder is not there to read.
fn variant(hash: &str) -> Option<String> {
    let dir = PathBuf::from(dilih_core::env::var_os("LARP_SHADERS_DIR").filter(|d| !d.is_empty())?).join("replace-lamp");
    if !dir.is_dir() {
        eprintln!("{}: not there, nothing read", dir.display());
        return None;
    }
    let path = dir.join(format!("{hash}.compute.lamp.hlsl"));
    Some(std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display())))
}

#[test]
fn replacements_keep_the_visibility_in_the_high_bits() {
    for hash in [
        "96ccb14ef981fd85",
        "0e64f14fae060d04",
        "002e93a6cc2aa355",
        "07c93bfb77fecebb",
        "dbdbf36298727135",
        "b1eb5db361c10621",
        "c07823591d4c66c0",
    ] {
        let Some(text) = variant(hash) else { return };
        let code: Vec<&str> = text
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect();
        let stores = code.iter().filter(|l| l.contains("mad(63.0f")).count();
        let ours = code
            .iter()
            .filter(|l| l.contains("mad(63.0f") && l.contains("<< 2u) |"))
            .count();
        assert!(
            stores > 0 && stores == ours,
            "{hash}: {ours} of {stores} stores ours"
        );
        let class_at_6 = code.iter().any(|l| l.contains(">> 6u) & 3u"));
        assert!(!class_at_6, "{hash} reads the class at bit 6");
    }
}

/// Whether `line` is `precise float _a = _b * _b;`: a value times itself. A comment
/// after the statement does not hide it.
fn squares(line: &str) -> bool {
    let statement = line.split("//").next().unwrap_or(line).trim();
    let Some(rest) = statement.strip_prefix("precise float _") else {
        return false;
    };
    let Some((_, product)) = rest.split_once(" = ") else {
        return false;
    };
    let Some((a, b)) = product.strip_suffix(';').and_then(|p| p.split_once(" * ")) else {
        return false;
    };
    a == b && a.starts_with('_')
}

#[test]
fn replacements_store_the_value_itself() {
    // Each program's reads and stores of the atlas.
    for (hash, reads, stores) in [
        ("96ccb14ef981fd85", 8, 4),
        ("0e64f14fae060d04", 4, 4),
        ("002e93a6cc2aa355", 2, 2),
        ("07c93bfb77fecebb", 1, 1),
        ("dbdbf36298727135", 2, 2),
        ("b1eb5db361c10621", 9, 2),
        ("c07823591d4c66c0", 9, 2),
    ] {
        let Some(text) = variant(hash) else { return };
        let code: Vec<&str> = text
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect();
        // A store rounds 63 times the value: no square root of it.
        let stored: Vec<&&str> = code.iter().filter(|l| l.contains("mad(63.0f")).collect();
        assert_eq!(stored.len(), stores, "{hash}: stores");
        for line in stored {
            assert!(
                !line.contains("sqrt("),
                "{hash} stores a square root: {}",
                line.trim()
            );
        }
        // A read takes the 6 bits times 1/63, 0 kept as 0, and that is the value: the
        // statement after those two does not square it.
        let read: Vec<usize> = (0..code.len())
            .filter(|&i| code[i].contains("0.01587301678955554962158203125f * "))
            .collect();
        assert_eq!(read.len(), reads, "{hash}: reads");
        for i in read {
            assert!(
                code[i + 1].contains("== 0.0f) ? 0.0f : "),
                "{hash}: {}",
                code[i + 1].trim()
            );
            assert!(
                !squares(code[i + 2]),
                "{hash} squares a read: {}",
                code[i + 2].trim()
            );
        }
    }
    assert!(squares("    precise float _15974 = _15970 * _15970;"));
    assert!(squares(
        "    precise float _15974 = _15970 * _15970; // squared"
    ));
    assert!(!squares("    precise float _15974 = _15970; // no square"));
    assert!(!squares("    precise float _15967 = 0.5f * _15966;"));
}

/// The names in `precise float _m = <1/9> * _s;`: (`_m`, `_s`).
fn ninth(line: &str) -> Option<(&str, &str)> {
    let rest = line.trim().strip_prefix("precise float ")?;
    let (mean, product) = rest.split_once(" = ")?;
    let sum = product
        .strip_prefix("0.111111111938953399658203125f * ")?
        .strip_suffix(';')?;
    (mean.starts_with('_') && sum.starts_with('_')).then_some((mean, sum))
}

#[test]
fn denoise_stores_the_mean_of_the_nine_lanes() {
    // The two denoise programs, and whether a group of the program is two tiles.
    for (hash, two_tiles) in [("b1eb5db361c10621", false), ("c07823591d4c66c0", true)] {
        let Some(text) = variant(hash) else { return };
        let code: Vec<&str> = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.starts_with("//"))
            .collect();
        // Eight reads of other lanes' values.
        let reads = code.iter().filter(|l| l.contains("= xch[")).count();
        assert_eq!(reads, 8, "{hash}: reads");
        // Their sum with the lane's own, times 1/9, once. The lanes of the reads take that
        // mean, and nothing takes the sum.
        let means: Vec<(&str, &str)> = code.iter().filter_map(|l| ninth(l)).collect();
        assert_eq!(means.len(), 1, "{hash}: the mean");
        let (mean, sum) = means[0];
        let last_add = format!("precise float {sum} = asfloat(");
        assert!(
            code.iter().any(|l| l.starts_with(&last_add)),
            "{hash}: {sum} is not the reads' sum"
        );
        let takes = |name: &str| {
            let select = format!(" ? asuint({name}) : ");
            code.iter()
                .filter(|l| l.starts_with("uint ") && l.contains(&select))
                .count()
        };
        assert_eq!(takes(mean), 1, "{hash}: the mean is not what is stored");
        assert_eq!(takes(sum), 0, "{hash}: the sum is stored");
        // Where a group is two tiles, the columns two lanes away stay in the lane's own
        // tile (v0 & 4 at the least, v0 | 3 at the most); one tile needs no such bound.
        let low = code.iter().any(|l| l.contains("(_73 & 4u)"));
        let high = code.iter().any(|l| l.contains("(_73 | 3u)"));
        assert_eq!((low, high), (two_tiles, two_tiles), "{hash}: columns");
    }
    assert_eq!(
        ninth("    precise float _5348 = 0.111111111938953399658203125f * _5347;"),
        Some(("_5348", "_5347"))
    );
    assert_eq!(
        ninth("    precise float _5347 = asfloat(_5309) + asfloat(_5303);"),
        None
    );
}

/// `CS_TraceShadowRays_Half`, `_Quarter`, `_Eighth` and `TraceShadowRays_FullAdaptive`.
const PROGRAMS: [&str; 4] = [
    "002e93a6cc2aa355",
    "0e64f14fae060d04",
    "96ccb14ef981fd85",
    "dbdbf36298727135",
];

/// The predicates of a source's statements `uint4 _a = WaveActiveBallot(_p);`, in its order.
fn balloted(source: &str) -> Vec<&str> {
    source
        .lines()
        .filter_map(|line| {
            let rest = line.trim_start().strip_prefix("uint4 _")?;
            let (_, call) = rest.split_once(" = WaveActiveBallot(")?;
            let predicate = call.trim_end().strip_suffix(");")?;
            let digits = predicate.strip_prefix('_')?;
            (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())).then_some(predicate)
        })
        .collect()
}

#[test]
fn each_reservation_is_counted_on_one_ballot() {
    for hash in PROGRAMS {
        let Some(source) = variant(hash) else { return };
        let predicates = balloted(&source);
        // Two reservations a program: its space in the atlas, then its entry for the denoiser.
        assert_eq!(predicates.len(), 2, "{hash}: {predicates:?}");
        assert_ne!(
            predicates[0], predicates[1],
            "{hash}: one predicate is balloted twice"
        );
    }
}

#[test]
fn the_reader_sees_a_second_ballot() {
    // The shape the programs had. Were it not read, the test above would pass on it.
    let was = concat!(
        "    uint4 _10 = WaveActiveBallot(_9);\n",
        "    if (_11)\n    {\n    }\n",
        "    uint4 _12 = WaveActiveBallot(_9);\r\n",
        "    uint4 _13 = _10;\n",
        "    uint4 _14 = WaveActiveBallot(4294967295u == _8);\n",
    );
    assert_eq!(balloted(was), ["_9", "_9"]);
}

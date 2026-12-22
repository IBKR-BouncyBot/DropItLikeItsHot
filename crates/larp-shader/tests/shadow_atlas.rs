//! `LARP_SHADOW_ATLAS_LAYOUT=1`: the ray-traced local shadows' atlas written and read as
//! `round(63 sqrt(v)) << 2 | min(class, 3)` by the replacements' `.atlas` variants, as by the
//! translated programs (`emit/by_hash/shadow_atlas.rs` and `emit/by_hash/fixes.rs`, whose tests are
//! in `src/`). After larpcity/larp PR #3096's test (eipastel).

use std::path::Path;

#[test]
fn replacement_variants_keep_the_visibility_in_the_high_bits() {
    let Some(dir) = dilih_core::env::var_os("LARP_SHADERS_DIR").map(|d| Path::new(&d).join("replace-atlas")) else {
        return;
    };
    if !dir.is_dir() {
        return;
    }
    for hash in [
        "96ccb14ef981fd85",
        "0e64f14fae060d04",
        "002e93a6cc2aa355",
        "07c93bfb77fecebb",
        "dbdbf36298727135",
        "b1eb5db361c10621",
        "c07823591d4c66c0",
    ] {
        let text = std::fs::read_to_string(dir.join(format!("{hash}.compute.atlas.hlsl"))).unwrap();
        let code: Vec<&str> = text.lines().filter(|l| !l.trim_start().starts_with("//")).collect();
        let stores = code.iter().filter(|l| l.contains("mad(63.0f")).count();
        let ours = code.iter().filter(|l| l.contains("mad(63.0f") && l.contains("<< 2u) |")).count();
        assert!(stores > 0 && stores == ours, "{hash}: {ours} of {stores} stores in the new layout");
        assert!(!code.iter().any(|l| l.contains(">> 6u) & 3u")), "{hash} reads the class at bit 6");
        assert!(!code.iter().any(|l| l.contains("mad(255.0f")), "{hash} still stores plain visibility");
    }
}

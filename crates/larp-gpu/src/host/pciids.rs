//! The adapter's PCI IDs as Windows' device interface path for it states them
//! (`\\?\PCI#VEN_10DE&DEV_2206&SUBSYS_403F1458&REV_A1#...`), for the pipeline blobs' scope
//! ([`super::windows_pipeline_identity`]).
//!
//! DXGI's adapter description can be told another device ID by a tool in the game's process:
//! the MFG Unlocker's GPU name override reports an RTX 3080 as an RTX 4090 from the second start
//! in a folder on, which gave the blobs a new scope and compiled every pipeline again. The
//! device path is Windows' own and cannot be told otherwise from the process. Where the path
//! states an ID it is taken; where it does not (no `PCI#` path, a field missing) DXGI's stays.
//! For an adapter whose IDs nobody overrides the two are the same numbers, so its scope (and
//! folder) does not change.
//!
//! The idea and its evidence are nerr-kodachrome (kodachromez) patch 9, "stable shader cache
//! scope", GPL-3.0-or-later; ours keeps the old hash's inputs and adopts no folders.

/// Vendor, device, subsystem and revision IDs, in the order the scope hashes them.
pub(super) type Ids = [u32; 4];

/// `dxgi`'s IDs with those the device path `path` (UTF-16, up to its first 0) states put in
/// their place.
pub(super) fn real_ids(path: &[u16], dxgi: Ids) -> Ids {
    let end = path.iter().position(|&u| u == 0).unwrap_or(path.len());
    let text = String::from_utf16_lossy(&path[..end]).to_ascii_uppercase();
    let mut ids = dxgi;
    // Only the hardware ID part: the path's segments are separated by '#', the IDs by '&'.
    let Some(hardware) = text.split('#').find(|s| s.contains("VEN_") && s.contains("DEV_")) else {
        return ids;
    };
    for field in hardware.split('&') {
        let (slot, digits, width) = if let Some(v) = field.strip_prefix("VEN_") {
            (0, v, 4)
        } else if let Some(v) = field.strip_prefix("DEV_") {
            (1, v, 4)
        } else if let Some(v) = field.strip_prefix("SUBSYS_") {
            (2, v, 8)
        } else if let Some(v) = field.strip_prefix("REV_") {
            (3, v, 2)
        } else {
            continue;
        };
        if digits.len() == width
            && let Ok(value) = u32::from_str_radix(digits, 16)
        {
            ids[slot] = value;
        }
    }
    ids
}

#[cfg(test)]
mod tests {
    use super::real_ids;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    const PATH: &str = r"\\?\PCI#VEN_10DE&DEV_2206&SUBSYS_403F1458&REV_A1#4&2a1b3c4d&0&0019#{1ca05180-a699-450a-9a0c-de4fbe3ddd89}";

    #[test]
    fn the_paths_ids_replace_the_reported_ones() {
        // The unlocker's override: DXGI says 0x2684 (an RTX 4090), the path the real 0x2206.
        assert_eq!(real_ids(&wide(PATH), [0x10de, 0x2684, 0x403f_1458, 0xa1]), [0x10de, 0x2206, 0x403f_1458, 0xa1]);
        // Not overridden: the same numbers come back, so the scope stays as it was.
        assert_eq!(real_ids(&wide(PATH), [0x10de, 0x2206, 0x403f_1458, 0xa1]), [0x10de, 0x2206, 0x403f_1458, 0xa1]);
        // Lower case and a path without its terminator read the same.
        let lower: Vec<u16> = PATH.to_ascii_lowercase().encode_utf16().collect();
        assert_eq!(real_ids(&lower, [1, 2, 3, 4]), [0x10de, 0x2206, 0x403f_1458, 0xa1]);
    }

    #[test]
    fn what_the_path_does_not_state_stays_dxgis() {
        let dxgi = [0x1002, 0x744c, 0x0e3a_1da2, 0xc8];
        assert_eq!(real_ids(&wide(""), dxgi), dxgi);
        assert_eq!(real_ids(&wide(r"\\?\ROOT#BasicRender#0000#{guid}"), dxgi), dxgi);
        // A field missing or malformed keeps its DXGI value.
        assert_eq!(real_ids(&wide(r"\\?\PCI#VEN_1002&DEV_744C#x"), dxgi), [0x1002, 0x744c, 0x0e3a_1da2, 0xc8]);
        assert_eq!(real_ids(&wide(r"\\?\PCI#VEN_1002&DEV_74X&REV_C#x"), dxgi), dxgi);
    }
}

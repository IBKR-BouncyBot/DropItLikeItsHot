use super::*;
use larp_shader::HwStage;

/// A container of signature parts: per part its elements as (name, index, register, type, mask).
fn container(parts: &[(&[u8; 4], &[(&str, u32, u32, u32, u8)])]) -> Vec<u8> {
    let bodies: Vec<Vec<u8>> = parts
        .iter()
        .map(|(_, elements)| {
            let names_at = 8 + 32 * elements.len();
            let mut body = Vec::new();
            let mut names = Vec::new();
            body.extend([elements.len() as u32, 8].iter().flat_map(|w| w.to_le_bytes()));
            for (name, index, register, kind, mask) in *elements {
                let words = [0, (names_at + names.len()) as u32, *index, 0, *kind, *register, u32::from(*mask), 0];
                body.extend(words.iter().flat_map(|w| w.to_le_bytes()));
                names.extend(name.bytes().chain([0]));
            }
            body.extend(names);
            body
        })
        .collect();
    let header = 0x20 + 4 * parts.len();
    let total = header + bodies.iter().map(|b| 8 + b.len()).sum::<usize>();
    let mut out = b"DXBC".to_vec();
    out.extend([0u8; 16]);
    out.extend([1u32, total as u32, parts.len() as u32].iter().flat_map(|w| w.to_le_bytes()));
    let mut at = header;
    for body in &bodies {
        out.extend((at as u32).to_le_bytes());
        at += 8 + body.len();
    }
    for ((fourcc, _), body) in parts.iter().zip(&bodies) {
        out.extend(*fourcc);
        out.extend((body.len() as u32).to_le_bytes());
        out.extend(body);
    }
    out
}

const INPUTS: [(&str, u32, u32, u32, u8); 2] = [("TEXCOORD", 0, 0, 3, 0xf), ("TEXCOORD", 1, 1, 3, 0x7)];
const TARGETS: [(&str, u32, u32, u32, u8); 2] = [("SV_Target", 0, 0, 3, 0xf), ("SV_Target", 1, 1, 1, 0x1)];

fn code(inputs: &[(&str, u32, u32, u32, u8)], outputs: &[(&str, u32, u32, u32, u8)]) -> Vec<u8> {
    container(&[(b"ISG1", inputs), (b"OSG1", outputs)])
}

/// A pixel program's translation: two tables, a constant, and on NVIDIA the host's zero at 16.
fn translation(nvidia: bool) -> HostShader {
    let user = |index, slot, root, dword| UserData { index, slot, root, dword };
    let mut user_data = vec![user(8, 0, RootType::Table, 0), user(9, 1, RootType::Table, 0), user(14, 4, RootType::Constants, 1)];
    if nvidia {
        user_data.push(user(16, 0, RootType::Other(USER_ZERO), 0));
    }
    HostShader {
        stage: HwStage::Ps,
        dxil: code(&INPUTS, &TARGETS),
        user_data,
        samplers: Vec::new(),
        static_samplers: Vec::new(),
        root_cbvs: Vec::new(),
        root_srvs: Vec::new(),
        root_uavs: Vec::new(),
        root_indexed_views: Vec::new(),
        half_views: Vec::new(),
        half_accesses: 0,
        lds_meetings: [0; 2],
        constant_reads: Vec::new(),
        slot_views: Vec::new(),
        const_roots: Vec::new(),
        table_roots: Vec::new(),
    }
}

const READS: &str = "dwords 20\nuser 8 0/Table/0\nuser 9 1/Table/0 # the second table\n\nuser 14 4/Constants/1\nzero 16\n";
const FIXED_ROWS: &str = "dwords 16\nuser 8 0/Table/0\nuser 14 4/Constants/1\n";

fn checked(name: &str, nvidia: bool, reads: &str, native: &[u8]) -> Result<HostShader, (Reason, String)> {
    check(name, &translation(nvidia), &parse(reads), native, nvidia, |_| None)
}

fn reason(r: Result<HostShader, (Reason, String)>) -> Reason {
    r.expect_err("refused").0
}

#[test]
fn a_reads_file_is_dwords_user_lines_and_a_zero() {
    let reads = parse(READS).unwrap();
    assert_eq!((reads.dwords, reads.zero, reads.user.len()), (20, Some(16), 3));
    assert_eq!(reads.user[2], UserData { index: 14, slot: 4, root: RootType::Constants, dword: 1 });
    assert_eq!(parse("dwords 20\nuser 17 0/Other(256)/0").unwrap().user[0].root, RootType::Other(256));
    assert!(parse("dwords 16\nuser 8 0/Tables/0").is_err());
    assert!(parse("dwords 16\nuser 8 0/Table").is_err());
    assert!(parse("dwords 16\nzero 4\nzero 5").is_err());
    assert!(parse("dwords 16\nuser 16 0/Table/0").is_err(), "a read past its buffer");
    assert!(parse("dwords 16\nzero 16").is_err());
}

#[test]
fn the_switch_names_all_or_some_programs() {
    for off in [None, Some(""), Some("0"), Some(" off ")] {
        assert!(!asked_by(off) && !wanted(off, "6539386abadf88c7"), "{off:?}");
    }
    for all in ["1", " all "] {
        assert!(asked_by(Some(all)) && wanted(Some(all), "6539386abadf88c7"));
    }
    let some = Some("6539386a, d9fcb8a4425fc59b");
    assert!(asked_by(some) && wanted(some, "6539386abadf88c7") && wanted(some, "d9fcb8a4425fc59b"));
    assert!(!wanted(some, "64ea0f3428db6a24"));
}

#[test]
fn a_program_with_the_translations_interface_is_taken() {
    // NVIDIA: its zero is the translation's own; the interface is unchanged.
    let with = checked("0000000000000001.pixel", true, READS, &code(&INPUTS, &TARGETS)).unwrap();
    assert_eq!(with.user_data, translation(true).user_data);
    // It may read fewer inputs, and fewer components of one.
    checked("0000000000000001.pixel", true, READS, &code(&[("TEXCOORD", 1, 1, 3, 0x3)], &TARGETS)).unwrap();
}

#[test]
fn its_zero_is_added_where_the_translation_has_none() {
    // Another card: the translation reads its rows as named and has no zero; the program's is
    // a dword the host must fill with 0, and the root constants grow to hold it.
    let with = checked("0000000000000001.pixel", false, READS, &code(&INPUTS, &TARGETS)).unwrap();
    assert_eq!(with.user_data.last(), Some(&UserData { index: 16, slot: 0, root: RootType::Other(USER_ZERO), dword: 0 }));
    assert_eq!(with.user_data_dwords(), 20);
    // Fixed rows are what that card's translations read too.
    checked("0000000000000001.pixel", false, FIXED_ROWS, &code(&INPUTS, &TARGETS)).unwrap();
}

#[test]
fn fixed_rows_are_refused_where_translations_add_the_zero() {
    let native = code(&INPUTS, &TARGETS);
    assert_eq!(reason(checked("0000000000000001.pixel", true, FIXED_ROWS, &native)), Reason::ZeroRow);
    // A zero at a dword the translation fills with something else.
    let other = READS.replace("zero 16", "zero 9");
    assert_eq!(reason(checked("0000000000000001.pixel", true, &other, &native)), Reason::ZeroRow);
    // A program that reads no user data has no row to add it to.
    checked("0000000000000001.pixel", true, "dwords 0\n", &native).unwrap();
}

#[test]
fn user_data_the_translation_does_not_read_is_refused() {
    let native = code(&INPUTS, &TARGETS);
    for reads in [
        READS.replace("user 9 1/Table/0", "user 10 2/Table/0"),
        READS.replace("user 14 4/Constants/1", "user 14 4/Constants/0"),
        READS.replace("user 8 0/Table/0", "user 8 0/Constants/0"),
        READS.replace("dwords 20", "dwords 24"),
    ] {
        assert_eq!(reason(checked("0000000000000001.pixel", true, &reads, &native)), Reason::UserData, "{reads}");
    }
}

#[test]
fn other_signatures_bindings_and_listed_programs_are_refused() {
    let name = "0000000000000001.pixel";
    // An input at another register, of another type, or one the translation has not.
    for input in [("TEXCOORD", 1, 2, 3, 0x7), ("TEXCOORD", 1, 1, 1, 0x7), ("TEXCOORD", 1, 1, 3, 0xf), ("COLOR", 0, 2, 3, 0xf)] {
        assert_eq!(reason(checked(name, true, READS, &code(&[input], &TARGETS))), Reason::Inputs, "{input:?}");
    }
    // A target less, a narrower one, another type.
    for outputs in [&TARGETS[..1], &[TARGETS[0], ("SV_Target", 1, 1, 3, 0x1)][..], &[("SV_Target", 0, 0, 3, 0x7), TARGETS[1]][..]] {
        assert_eq!(reason(checked(name, true, READS, &code(&INPUTS, outputs))), Reason::Outputs);
    }
    let bound = check(name, &translation(true), &parse(READS), &code(&INPUTS, &TARGETS), true, |_| Some("raw SRV t253 space1".to_owned()));
    assert_eq!(reason(bound), Reason::Bindings);
    let unreadable = check(name, &translation(true), &Err("no .reads file beside it".to_owned()), &code(&INPUTS, &TARGETS), true, |_| None);
    assert_eq!(reason(unreadable), Reason::Declaration);
    assert_eq!(reason(checked("89a622617919c92a.mesh", true, READS, &code(&INPUTS, &TARGETS))), Reason::Listed);
}

#[test]
fn refusals_are_counted_by_reason() {
    let of = |why: &str| counts().1.iter().find(|r| r.0 == why).unwrap().1;
    let before = (of("zero_row"), of("outputs"));
    refuse(Reason::ZeroRow);
    assert!(of("zero_row") > before.0);
    assert_eq!(of("outputs"), before.1);
}

#[test]
fn a_pipeline_with_a_native_program_is_made_with_its_twin_first() {
    let mut asked = Vec::new();
    let make = |asked: &mut Vec<bool>, refused: Option<bool>| {
        asked.clear();
        pair(true, |native| {
            asked.push(native);
            (refused != Some(native)).then_some(if native { "native" } else { "twin" })
        })
    };
    let before = live_counts();
    assert_eq!(make(&mut asked, None), (Some("native"), Some("twin")));
    assert_eq!(asked, [false, true]);
    // The twin refused: the pipeline stands alone. The pipeline refused: nothing, no twin.
    assert_eq!(make(&mut asked, Some(false)), (Some("native"), None));
    assert_eq!(make(&mut asked, Some(true)), (None, None));
    assert_eq!(asked, [false, true]);
    let after = live_counts();
    assert_eq!((after[0] - before[0], after[1] - before[1]), (1, 1));
    // Without a native program: made once, and not counted.
    let mut asked = Vec::new();
    let made = pair(false, |native| {
        asked.push(native);
        Some(())
    });
    assert_eq!((made, asked), ((Some(()), None), vec![true]));
    assert_eq!(live_counts()[..2], after[..2]);
}

#[test]
fn pipeline_sets_are_counted_by_arm() {
    let before = live_counts();
    bound(true);
    bound(true);
    bound(false);
    let after = live_counts();
    assert_eq!((after[2] - before[2], after[3] - before[3]), (1, 2));
}

/// A bind takes the arm the live switch names, the native one unless it says 0.
#[test]
fn binds_follow_the_live_switch() {
    use larp_core::live;
    let env = live_on();
    for (value, on) in [(Some(0), false), (Some(1), true), (Some(0), false), (None, env)] {
        live::force(&live::NATIVE_DRAWS_LIVE, value);
        assert_eq!(live_on(), on, "{value:?}");
    }
}

/// The local native programs against the title's own: with `LARP_CREATED_SHADERS` (larp's copy
/// of the containers the title created, `created-shaders.bin` of its cache's `pipelines`
/// folder) and `LARP_SHADER_REPLACE` (the folder with the `.native.dxil` files) set, each
/// program is translated as on NVIDIA and its native program checked as at its first use; the
/// interface and the verdict are printed (`--nocapture`). `LARP_SHADER_SAVE_ONLY=<hash>,..`
/// adds programs without a file, and `LARP_SHADER_SAVE=<dir>` keeps the translations there.
/// Nothing of it is in the repository: without the two names nothing is checked.
#[test]
fn the_local_natives_against_the_titles_programs() {
    let (Some(created), Some(dir)) = (dilih_core::env::var_os("LARP_CREATED_SHADERS"), dilih_core::env::var_os("LARP_SHADER_REPLACE")) else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    let mut natives: HashMap<String, Native> = HashMap::new();
    for path in std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()) {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_owned();
        if let Some((hash, stage, _)) = key(&name) {
            let (_, file) = crate::shader_replace::load(&path).unwrap_or_else(|why| panic!("{name}: {why}"));
            let reads = std::fs::read_to_string(path.with_extension("reads")).map_err(|e| e.to_string()).and_then(|t| parse(&t));
            natives.insert(format!("{hash}.{stage}"), Native { file, reads });
        }
    }
    let only = dilih_core::env::var("LARP_SHADER_SAVE_ONLY").unwrap_or_default();
    let asked = |hash: &str| only.split(',').any(|h| !h.trim().is_empty() && hash.starts_with(h.trim()));
    let save = dilih_core::env::var_os("LARP_SHADER_SAVE").map(std::path::PathBuf::from);
    let file = std::fs::read(created).unwrap();
    assert_eq!(&file[..8], b"VICPSHD1");
    larp_shader::emit::set_host_vendor(0x10DE);
    let (mut at, mut seen, mut refused) = (8, 0, 0);
    while at + 4 <= file.len() {
        let len = u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) as usize;
        let Some(bytes) = file.get(at + 4..at + 4 + len) else { break };
        at += 4 + len;
        let hash = blake3::hash(bytes).to_hex()[..16].to_owned();
        if !asked(&hash) && !natives.keys().any(|k| k.starts_with(&hash)) {
            continue;
        }
        let host = match larp_shader::emit::translate(bytes) {
            Ok(host) => host,
            Err(e) => {
                println!("{hash}: does not translate ({e})");
                continue;
            }
        };
        let stage = crate::shader_replace::stage_name(host.stage).unwrap_or("?");
        let name = format!("{hash}.{stage}");
        seen += 1;
        println!("{name}: {}", crate::shader_replace::interface(&host));
        println!("  inputs {}\n  outputs {}", elements(&signature(&host.dxil, FourCC::ISG1)), elements(&signature(&host.dxil, FourCC::OSG1)));
        if let Some(save) = &save {
            std::fs::create_dir_all(save).unwrap();
            std::fs::write(save.join(format!("{name}.dxil")), &host.dxil).unwrap();
        }
        if let Some(native) = natives.get(&name) {
            let undeclared = |with: &HostShader| crate::shader_replace::undeclared(&native.file, with).map(|b| b.to_string());
            match check(&name, &host, &native.reads, &native.file.bytes, true, undeclared) {
                Ok(with) => println!("  ADOPTED with {} user-data dwords", with.user_data_dwords()),
                Err((reason, why)) => {
                    refused += 1;
                    println!("  REFUSED ({reason:?}): {why}");
                }
            }
        }
    }
    larp_shader::emit::set_host_vendor(0);
    println!("{seen} programs found, {} native files, {refused} refused", natives.len());
}

//! A zlib request whose stream does not decode: why the decoder stopped, the steps that may
//! still give the title correct bytes, and what the destination holds when none does.
//!
//! The title never reads a storage request's result: when the status entry completes it uses
//! the destination as if every read had worked. So only the bytes matter. Every failure gets
//! one warning line naming why the decoder stopped ([`Stop`]), the bytes in and out at that
//! point and the source's first 16 bytes ([`why`]). Then, in order, stopping at the first
//! that gives a whole result ([`recover`], `LARP_ZLIB_RECOVER`, on):
//!
//! 1. the source read again past any cache or shared handle, and decoded again (a bad read);
//! 2. only the checksum is wrong and the stream ended cleanly within the destination: its
//!    output is kept;
//! 3. the header is rejected: the same bytes decoded as raw deflate, kept if that ends cleanly
//!    within the destination;
//! 4. (`LARP_ZLIB_KEEP_TRUNCATED`, off) the destination fills before the stream ends: its
//!    first destination-size bytes are kept.
//!
//! All run only after the decode failed, so a stream that decodes today gets the same bytes.
//! When none gives a result, the destination holds the bytes decoded before the stop, then
//! zeros (`LARP_ZLIB_ZERO_TAIL`, on) rather than what it held: the same on every run. The
//! request keeps its error; the user is told the file is damaged (`dstorage::damaged`).
//! Recovered bytes are never kept for later (the decoded store, `LARP_DSTORAGE_SAME`).
//!
//! Clean room: written from a functional spec of the title's behaviour, no title code.

use std::sync::OnceLock;

use super::HRESULT;

/// Why a decode of a zlib stream (RFC 1950) stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stop {
    /// The first two bytes are no zlib header (method, window or check bits).
    BadHeader,
    /// The header asks for a preset dictionary, which nobody gives.
    PresetDictionary,
    /// The deflate data is damaged.
    DataError,
    /// The data ended cleanly but the Adler-32 trailer does not match it.
    Checksum,
    /// The source ended before the stream did (the trailer included).
    InputExhausted,
    /// The output reached the destination's size before the stream ended.
    OutputFull,
    /// A second decode found nothing wrong.
    None,
}

impl std::fmt::Display for Stop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Stop::BadHeader => "header rejected",
            Stop::PresetDictionary => "preset dictionary asked for",
            Stop::DataError => "data error",
            Stop::Checksum => "checksum mismatch",
            Stop::InputExhausted => "input ran out",
            Stop::OutputFull => "output full before the end",
            Stop::None => "no fault found on a second decode",
        })
    }
}

/// A failed stream decoded again, step by step, into memory of our own.
pub(super) struct Diagnosis {
    pub(super) stop: Stop,
    /// Source bytes read when the decoder stopped (header and trailer counted).
    pub(super) consumed: usize,
    /// Bytes produced by then, at most the destination's size.
    pub(super) produced: usize,
    /// The deflate data ended cleanly within the destination.
    pub(super) clean_end: bool,
    /// What was produced: the destination's size and one byte more (to tell a stream that
    /// overflows from one that fits exactly).
    out: Vec<u8>,
}

impl Diagnosis {
    /// The bytes produced before the stop.
    pub(super) fn produced(&self) -> &[u8] {
        &self.out[..self.produced]
    }
}

/// Whether `b0 b1` are a zlib header: deflate, a window of at most 32 KiB, check bits right.
pub(super) fn header_ok(source: &[u8]) -> bool {
    let &[b0, b1, ..] = source else { return false };
    b0 & 0x0f == 8 && (b0 >> 4) <= 7 && ((u16::from(b0) << 8) | u16::from(b1)) % 31 == 0
}

/// How a raw deflate decode ended.
#[derive(Debug, PartialEq, Eq)]
enum End {
    /// The final block's end.
    Clean,
    Data,
    /// No room left in `out`.
    Full,
    /// No input left.
    Short,
}

/// `source` as raw deflate (`window_bits` 8..=15) into `out`: how it ended, bytes in, bytes out.
fn raw_into(source: &[u8], out: &mut [u8], window_bits: u8) -> (End, usize, usize) {
    let mut state = zlib_rs::Inflate::new(false, window_bits);
    let (mut at_in, mut at_out) = (0usize, 0usize);
    let end = loop {
        match state.decompress(&source[at_in..], &mut out[at_out..], zlib_rs::InflateFlush::NoFlush) {
            Ok(zlib_rs::Status::StreamEnd) => break End::Clean,
            Ok(_) => {
                let (next_in, next_out) = (state.total_in() as usize, state.total_out() as usize);
                if next_in == at_in && next_out == at_out {
                    break if next_out == out.len() { End::Full } else { End::Short };
                }
                (at_in, at_out) = (next_in, next_out);
            }
            Err(_) => break End::Data,
        }
    };
    (end, state.total_in() as usize, state.total_out() as usize)
}

/// Decodes `source`, a zlib stream for a destination of `out_len` bytes, again: where and why
/// it stops.
pub(super) fn diagnose(source: &[u8], out_len: usize) -> Diagnosis {
    let mut d = Diagnosis { stop: Stop::None, consumed: 0, produced: 0, clean_end: false, out: vec![0; out_len + 1] };
    if source.len() < 2 {
        d.stop = Stop::InputExhausted;
        d.consumed = source.len();
        return d;
    }
    if !header_ok(source) {
        d.stop = Stop::BadHeader;
        return d;
    }
    d.consumed = 2;
    if source[1] & 0x20 != 0 {
        d.stop = Stop::PresetDictionary;
        return d;
    }
    // The header's window, as a zlib decoder holds the stream to it.
    let (end, used, made) = raw_into(&source[2..], &mut d.out, (source[0] >> 4) + 8);
    d.consumed += used;
    d.produced = made.min(out_len);
    d.stop = match end {
        End::Clean if made <= out_len => {
            d.clean_end = true;
            match source.get(d.consumed..d.consumed + 4) {
                None => {
                    d.consumed = source.len();
                    Stop::InputExhausted
                }
                Some(trailer) => {
                    d.consumed += 4;
                    let want = u32::from_be_bytes(trailer.try_into().expect("4 bytes"));
                    if zlib_rs::adler32::adler32(1, d.produced()) == want { Stop::None } else { Stop::Checksum }
                }
            }
        }
        End::Clean | End::Full => Stop::OutputFull,
        End::Data => Stop::DataError,
        End::Short => Stop::InputExhausted,
    };
    d
}

/// The first 16 bytes of `source` in hex.
pub(super) fn hex16(source: &[u8]) -> String {
    if source.is_empty() {
        return "(empty)".into();
    }
    source.iter().take(16).map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ")
}

/// The failure line's reason: why the decoder stopped, bytes in and out then, the source's
/// first bytes and whether they start with a zlib header.
pub(super) fn why(d: &Diagnosis, source: &[u8], out_len: usize) -> String {
    format!(
        "zlib: {} after {} bytes in, {} bytes out (of {out_len}); source starts {} (zlib header {})",
        d.stop,
        d.consumed,
        d.produced,
        hex16(source),
        if header_ok(source) { "valid" } else { "invalid" }
    )
}

/// The switches of this module, read once.
#[derive(Clone, Copy, Debug)]
pub(super) struct Switches {
    /// `LARP_ZLIB_RECOVER` (on): recovery steps 1 to 3.
    pub(super) recover: bool,
    /// `LARP_ZLIB_KEEP_TRUNCATED` (off): step 4, with `recover`.
    pub(super) keep_truncated: bool,
    /// `LARP_ZLIB_ZERO_TAIL` (on): an unrecovered destination's unwritten part zeroed.
    pub(super) zero_tail: bool,
}

pub(super) fn switches() -> Switches {
    static ON: OnceLock<Switches> = OnceLock::new();
    *ON.get_or_init(|| Switches {
        recover: dilih_core::switch::on("LARP_ZLIB_RECOVER"),
        keep_truncated: dilih_core::switch::on("LARP_ZLIB_KEEP_TRUNCATED"),
        zero_tail: dilih_core::switch::on("LARP_ZLIB_ZERO_TAIL"),
    })
}

/// Which step gave the bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Recovery {
    /// Step 1; whether the bytes differed from the first read's.
    FreshRead { differed: bool },
    ChecksumOnly,
    RawDeflate,
    Truncated,
}

impl std::fmt::Display for Recovery {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Recovery::FreshRead { differed: true } => {
                f.write_str("a fresh read of the source decoded (its bytes differed from the first read: a bad read)")
            }
            Recovery::FreshRead { differed: false } => {
                f.write_str("a fresh read of the source decoded (the same bytes as the first read)")
            }
            Recovery::ChecksumOnly => f.write_str("only the checksum was wrong: the complete output is kept"),
            Recovery::RawDeflate => f.write_str("the header was rejected: the bytes decoded as raw deflate"),
            Recovery::Truncated => f.write_str(
                "the destination filled before the stream ended: its first bytes are kept (LARP_ZLIB_KEEP_TRUNCATED)",
            ),
        }
    }
}

pub(super) enum Outcome {
    /// `out` holds a result of this many bytes, by this step.
    Recovered(usize, Recovery),
    /// Nothing recovered: the last source's diagnosis.
    Failed(Diagnosis),
}

/// The recovery steps for a stream that failed to decode into `out`, `first` its diagnosis.
/// `decode` is the decoder the request used; `reread` reads the source again, fresh (`None`:
/// the read failed).
pub(super) fn recover(
    source: &[u8],
    out: &mut [u8],
    first: Diagnosis,
    switches: Switches,
    decode: impl Fn(&[u8], &mut [u8]) -> Result<usize, HRESULT>,
    reread: impl FnOnce() -> Option<Vec<u8>>,
) -> Outcome {
    if !switches.recover {
        return Outcome::Failed(first);
    }
    let mut d = first;
    let mut fresh = None;
    // 1. A fresh read.
    if let Some(again) = reread() {
        let differed = again != source;
        if let Ok(n) = decode(&again, out) {
            return Outcome::Recovered(n, Recovery::FreshRead { differed });
        }
        if differed {
            d = diagnose(&again, out.len());
            fresh = Some(again);
        }
    }
    let source = fresh.as_deref().unwrap_or(source);
    // 2. Only the checksum.
    if d.stop == Stop::Checksum && d.clean_end {
        let n = d.produced;
        out[..n].copy_from_slice(d.produced());
        return Outcome::Recovered(n, Recovery::ChecksumOnly);
    }
    // 3. Raw deflate.
    if matches!(d.stop, Stop::BadHeader | Stop::PresetDictionary) {
        let mut raw = vec![0; out.len() + 1];
        if let (End::Clean, _, n) = raw_into(source, &mut raw, 15)
            && n <= out.len()
        {
            out[..n].copy_from_slice(&raw[..n]);
            return Outcome::Recovered(n, Recovery::RawDeflate);
        }
    }
    // 4. Truncated.
    if switches.keep_truncated && d.stop == Stop::OutputFull {
        out.copy_from_slice(&d.out[..out.len()]);
        return Outcome::Recovered(out.len(), Recovery::Truncated);
    }
    Outcome::Failed(d)
}

/// An unrecovered destination: the bytes decoded before the stop, then zeros.
pub(super) fn zero_tail(out: &mut [u8], d: &Diagnosis) {
    let n = d.produced.min(out.len());
    out[..n].copy_from_slice(&d.out[..n]);
    out[n..].fill(0);
}

/// `len` bytes of `file` at `offset` through a handle of its own opened past the system's
/// file cache (`FILE_FLAG_NO_BUFFERING`: sector-aligned reads into aligned memory), else
/// through a plain handle of its own, else through `file`.
pub(super) fn read_fresh(file: &std::fs::File, offset: u64, len: usize) -> std::io::Result<Vec<u8>> {
    use std::os::windows::fs::FileExt;
    if let Some(uncached) = reopen(file, true)
        && let Ok(bytes) = read_aligned(&uncached, offset, len)
    {
        return Ok(bytes);
    }
    let own = reopen(file, false);
    let file = own.as_ref().unwrap_or(file);
    let mut out = vec![0; len];
    let mut done = 0;
    while done < len {
        match file.seek_read(&mut out[done..], offset + done as u64)? {
            0 => return Err(std::io::ErrorKind::UnexpectedEof.into()),
            n => done += n,
        }
    }
    Ok(out)
}

/// `file` opened again, read-only (`uncached`: past the system's file cache).
fn reopen(file: &std::fs::File, uncached: bool) -> Option<std::fs::File> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_NO_BUFFERING, FILE_SHARE_READ, ReOpenFile};
    const GENERIC_READ: u32 = 0x8000_0000;
    let flags = if uncached { FILE_FLAG_NO_BUFFERING } else { 0 };
    // SAFETY: `file` is an open handle; the new one is ours alone.
    let handle = unsafe { ReOpenFile(file.as_raw_handle(), GENERIC_READ, FILE_SHARE_READ, flags) };
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        return None;
    }
    // SAFETY: a handle we just opened and nobody else owns.
    Some(unsafe { std::fs::File::from_raw_handle(handle) })
}

/// Reads through an uncached handle: whole 4 KiB sectors (a multiple of every drive's) into
/// memory aligned to them, then the asked bytes cut out.
fn read_aligned(file: &std::fs::File, offset: u64, len: usize) -> std::io::Result<Vec<u8>> {
    use std::os::windows::fs::FileExt;
    const SECTOR: usize = 4096;
    let start = offset & !(SECTOR as u64 - 1);
    let skip = (offset - start) as usize;
    let span = (skip + len).div_ceil(SECTOR).max(1) * SECTOR;
    let mut memory = vec![0u8; span + SECTOR];
    let align = memory.as_ptr().align_offset(SECTOR);
    let buffer = &mut memory[align..align + span];
    let mut done = 0;
    // Whole sectors each time: a read that ends at the file's end returns fewer, and stops.
    while done < skip + len {
        match file.seek_read(&mut buffer[done..], start + done as u64)? {
            0 => break,
            n => done += n,
        }
        if done % SECTOR != 0 {
            break;
        }
    }
    if done < skip + len {
        return Err(std::io::ErrorKind::UnexpectedEof.into());
    }
    Ok(buffer[skip..skip + len].to_vec())
}

#[cfg(test)]
mod tests {
    use super::super::{INVALID_DATA, zlib_rs_into};
    use super::*;

    fn zlib(raw: &[u8]) -> Vec<u8> {
        let mut out = vec![0u8; zlib_rs::compress_bound(raw.len())];
        let (n, rc) = zlib_rs::compress_slice(&mut out, raw, zlib_rs::DeflateConfig::new(6));
        assert_eq!(rc, zlib_rs::ReturnCode::Ok);
        let n = n.len();
        out.truncate(n);
        out
    }

    /// `raw` as raw deflate (no header, no trailer).
    fn deflate(raw: &[u8]) -> Vec<u8> {
        let mut c = zlib_rs::Deflate::new(6, false, 15);
        let mut out = vec![0u8; zlib_rs::compress_bound(raw.len()) + 64];
        let status = c.compress(raw, &mut out, zlib_rs::DeflateFlush::Finish).unwrap();
        assert_eq!(status, zlib_rs::Status::StreamEnd);
        out.truncate(c.total_out() as usize);
        out
    }

    fn data(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i * 7 / 3 + i / 61) as u8 ^ b"streamed chunk "[i % 15]).collect()
    }

    const ON: Switches = Switches { recover: true, keep_truncated: false, zero_tail: true };
    const ALL: Switches = Switches { recover: true, keep_truncated: true, zero_tail: true };
    const OFF: Switches = Switches { recover: false, keep_truncated: false, zero_tail: true };

    /// The chain as `inflate_request` runs it, minus the request: the result, and `out`
    /// after it (zeroed tail on a failure, as with the switch).
    fn run(source: &[u8], size: usize, s: Switches, reread: Option<Vec<u8>>) -> (Result<(usize, Option<Recovery>), Stop>, Vec<u8>) {
        let mut out = vec![0xAAu8; size];
        if let Ok(n) = zlib_rs_into(source, &mut out) {
            return (Ok((n, None)), out);
        }
        let d = diagnose(source, size);
        match recover(source, &mut out, d, s, zlib_rs_into, || reread) {
            Outcome::Recovered(n, how) => (Ok((n, Some(how))), out),
            Outcome::Failed(d) => {
                if s.zero_tail {
                    zero_tail(&mut out, &d);
                }
                (Err(d.stop), out)
            }
        }
    }

    #[test]
    fn headers() {
        assert!(header_ok(&[0x78, 0x9c]) && header_ok(&[0x78, 0x01]) && header_ok(&[0x78, 0xda]) && header_ok(&[0x08, 0x1d]));
        assert!(!header_ok(&[0x78, 0x9d]), "check bits");
        assert!(!header_ok(&[0x79, 0x9c]), "method");
        assert!(!header_ok(&[0x88, 0x98]), "window over 32 KiB");
        assert!(!header_ok(&[0x78]) && !header_ok(&[]));
        assert_eq!(hex16(&[]), "(empty)");
        assert_eq!(hex16(&[0x78, 0x9c, 0x0b]), "78 9c 0b");
        assert_eq!(hex16(&[0xab; 40]).split(' ').count(), 16);
    }

    /// Valid streams decode as today: same bytes, same count, the tail of a larger destination
    /// untouched, no recovery involved. Recovery steps never run for them.
    #[test]
    fn valid_streams_are_unchanged() {
        for len in [0usize, 1, 31, 472, 4096, 70_000] {
            let raw = data(len);
            let stream = zlib(&raw);
            for size in [len, len + 9] {
                let mut today = vec![0xAAu8; size];
                let n = zlib_rs_into(&stream, &mut today).unwrap();
                for s in [ON, ALL, OFF] {
                    let (result, out) = run(&stream, size, s, Some(vec![1, 2, 3]));
                    assert_eq!(result, Ok((n, None)), "{len} into {size}");
                    assert_eq!(out, today, "{len} into {size}");
                }
                assert_eq!(&today[..len], &raw[..]);
                assert!(today[len..].iter().all(|&b| b == 0xAA));
                let d = diagnose(&stream, size);
                assert_eq!((d.stop, d.consumed, d.produced, d.clean_end), (Stop::None, stream.len(), len, true));
            }
        }
    }

    #[test]
    fn a_wrong_checksum_keeps_the_complete_output() {
        let raw = data(472);
        let mut stream = zlib(&raw);
        *stream.last_mut().unwrap() ^= 0x40;
        let d = diagnose(&stream, 472);
        assert_eq!((d.stop, d.consumed, d.produced, d.clean_end), (Stop::Checksum, stream.len(), 472, true));
        let line = why(&d, &stream, 472);
        assert!(line.starts_with(&format!("zlib: checksum mismatch after {} bytes in, 472 bytes out (of 472); source starts 78 9c", stream.len())), "{line}");
        assert!(line.ends_with("(zlib header valid)"), "{line}");
        let (result, out) = run(&stream, 472, ON, None);
        assert_eq!(result, Ok((472, Some(Recovery::ChecksumOnly))));
        assert_eq!(out, raw);
        // Off: fails, and the output decoded before the stop is all of it.
        let (result, out) = run(&stream, 480, OFF, None);
        assert_eq!(result, Err(Stop::Checksum));
        assert_eq!(&out[..472], &raw[..]);
        assert_eq!(&out[472..], &[0; 8]);
        // A trailer cut short: input ran out, the data whole; kept by no step.
        let mut cut = zlib(&raw);
        cut.truncate(cut.len() - 2);
        assert_eq!(diagnose(&cut, 472).stop, Stop::InputExhausted);
        assert_eq!(run(&cut, 472, ALL, None).0, Err(Stop::InputExhausted));
    }

    #[test]
    fn raw_deflate_is_tried_when_the_header_is_rejected() {
        let raw = b"raw deflate, no header: ".repeat(40);
        let stream = deflate(&raw);
        assert!(!header_ok(&stream), "the test needs a stream that does not start like a zlib header");
        let d = diagnose(&stream, raw.len());
        assert_eq!((d.stop, d.consumed, d.produced), (Stop::BadHeader, 0, 0));
        assert!(why(&d, &stream, raw.len()).ends_with("(zlib header invalid)"));
        let (result, out) = run(&stream, raw.len() + 4, ON, None);
        assert_eq!(result, Ok((raw.len(), Some(Recovery::RawDeflate))));
        assert_eq!(&out[..raw.len()], &raw[..]);
        assert_eq!(&out[raw.len()..], &[0xAA; 4], "a shorter stream leaves the tail, as a decode does");
        // Larger than the destination as raw deflate too: not taken; all zeros (nothing decoded).
        let (result, out) = run(&stream, raw.len() - 1, ON, None);
        assert_eq!(result, Err(Stop::BadHeader));
        assert!(out.iter().all(|&b| b == 0));
        // A header asking for a dictionary.
        let mut dict = vec![0x78, 0xbb];
        assert!(header_ok(&dict));
        dict.extend_from_slice(&[0, 0, 0, 1]);
        assert_eq!(diagnose(&dict, 16).stop, Stop::PresetDictionary);
        assert_eq!(diagnose(&dict, 16).consumed, 2);
    }

    #[test]
    fn a_stream_cut_short_is_not_recovered_and_its_tail_is_zeroed() {
        let raw = data(4096);
        let stream = zlib(&raw);
        let cut = &stream[..stream.len() / 2];
        let d = diagnose(cut, 4096);
        assert_eq!(d.stop, Stop::InputExhausted);
        assert_eq!(d.consumed, cut.len());
        assert!(d.produced > 0 && d.produced < 4096);
        let produced = d.produced;
        let (result, out) = run(cut, 4096, ALL, None);
        assert_eq!(result, Err(Stop::InputExhausted));
        assert_eq!(&out[..produced], &raw[..produced]);
        assert!(out[produced..].iter().all(|&b| b == 0));
        // Zero tail off: what the decoder left, nothing more.
        let (_, out) = run(cut, 4096, Switches { zero_tail: false, ..ALL }, None);
        assert!(out[produced..].contains(&0xAA));
        // Damaged data inside the stream.
        let mut bad = stream.clone();
        for b in &mut bad[10..20] {
            *b = 0xff;
        }
        assert_eq!(run(&bad, 4096, ALL, None).0, Err(Stop::DataError));
    }

    #[test]
    fn an_overlong_stream_is_kept_truncated_only_with_its_switch() {
        let raw = data(1000);
        let stream = zlib(&raw);
        let d = diagnose(&stream, 600);
        assert_eq!((d.stop, d.produced, d.clean_end), (Stop::OutputFull, 600, false));
        let (result, out) = run(&stream, 600, ON, None);
        assert_eq!(result, Err(Stop::OutputFull));
        assert_eq!(out, raw[..600], "the bytes decoded before the stop fill it");
        let (result, out) = run(&stream, 600, ALL, None);
        assert_eq!(result, Ok((600, Some(Recovery::Truncated))));
        assert_eq!(out, raw[..600]);
        // A stream that overflows by one byte, and into no room at all.
        assert_eq!(diagnose(&stream, 999).stop, Stop::OutputFull);
        assert_eq!(diagnose(&stream, 0).stop, Stop::OutputFull);
        assert_eq!(run(&stream, 0, ALL, None).0, Ok((0, Some(Recovery::Truncated))));
    }

    #[test]
    fn a_fresh_read_is_decoded_first() {
        let raw = data(472);
        let good = zlib(&raw);
        let mut bad = good.clone();
        bad[good.len() / 2] ^= 0xff;
        bad[good.len() / 2 + 1] ^= 0xff;
        let (result, out) = run(&bad, 472, ON, Some(good.clone()));
        assert_eq!(result, Ok((472, Some(Recovery::FreshRead { differed: true }))));
        assert_eq!(out, raw);
        // The fresh bytes are the ones later steps look at: a fresh read with only its checksum
        // wrong.
        let mut checksum = good.clone();
        *checksum.last_mut().unwrap() ^= 1;
        let (result, out) = run(&bad, 472, ON, Some(checksum));
        assert_eq!(result, Ok((472, Some(Recovery::ChecksumOnly))));
        assert_eq!(out, raw);
        // Off: not read again.
        assert!(run(&bad, 472, OFF, Some(good.clone())).0.is_err());
        // The first decode failed and the same bytes decode the second time.
        let mut out = vec![0u8; 472];
        let outcome = recover(&good, &mut out, diagnose(&good, 472), ON, zlib_rs_into, || Some(good.clone()));
        assert!(matches!(outcome, Outcome::Recovered(472, Recovery::FreshRead { differed: false })));
        assert_eq!(out, raw);
        // A fresh read that fails: the next steps run on the first bytes.
        let mut checksum = good.clone();
        *checksum.last_mut().unwrap() ^= 1;
        assert_eq!(run(&checksum, 472, ON, None).0, Ok((472, Some(Recovery::ChecksumOnly))));
        // The configured decoder refusing everything: the fresh read does not help, step 2 does.
        let refuse = |_: &[u8], _: &mut [u8]| -> Result<usize, HRESULT> { Err(INVALID_DATA) };
        let mut out = vec![0u8; 472];
        let outcome = recover(&checksum, &mut out, diagnose(&checksum, 472), ON, refuse, || Some(checksum.clone()));
        assert!(matches!(outcome, Outcome::Recovered(472, Recovery::ChecksumOnly)));
    }

    /// The fresh read of a file, past the cache, at offsets and lengths that are not sector
    /// multiples, up to the file's end; and past it, an error.
    #[test]
    fn a_fresh_file_read_returns_the_asked_bytes() {
        let path = std::env::temp_dir().join(format!("larp-zlibfail-{}.bin", std::process::id()));
        let bytes: Vec<u8> = (0..10_000u32).map(|i| (i * 31 + i / 256) as u8).collect();
        std::fs::write(&path, &bytes).unwrap();
        let file = std::fs::File::open(&path).unwrap();
        for (offset, len) in [(0usize, 16usize), (1, 265), (4095, 2), (4096, 4096), (8000, 2000), (9999, 1), (0, 10_000)] {
            assert_eq!(read_fresh(&file, offset as u64, len).unwrap(), bytes[offset..offset + len], "{offset} {len}");
            assert_eq!(read_aligned(&reopen(&file, true).unwrap(), offset as u64, len).unwrap(), bytes[offset..offset + len]);
        }
        assert!(read_fresh(&file, 9990, 20).is_err());
        drop(file);
        let _ = std::fs::remove_file(&path);
    }
}

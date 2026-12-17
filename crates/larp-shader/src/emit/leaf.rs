//! The sun shadows' alpha test (`LARP_SUN_LEAF_ALPHA`), emitted at a candidate's commit
//! ([`super::rayquery`], J) of the programs `by_hash/leaf_alpha.rs` lists: the twenty
//! RTShadowTrace32HQ / TemporalHQ programs, whose candidate bodies read no texture
//! coordinates of the triangle, so that a leaf card or a fence shadows the sun as its whole
//! triangles.
//!
//! The test is zeldapkmn's (zeldapkmn/larp-RT, branch `v1.3.0-patched`, commits 60d5d4a16 and
//! bb6e5732e, GPL-3.0-or-later; CREDITS.md), which 1.4 shipped as compiled replacement files;
//! here the translator emits it itself, as its own instructions, and no file is read. It is
//! the alpha test the title's local lights make, on the records the sun's bodies already read.
//!
//! What a body decides for a non-opaque candidate, by its material record R (116 bytes, at
//! record number `(instance contribution & 0x3FFF) + geometry index` of the pass's records):
//! 1. R +4 bit 5 set: a texture at a coordinate made of the candidate's position decides;
//! 2. else `R & 7 == 3`: the candidate commits, the whole triangle;
//! 3. else it is rejected.
//!
//! What this adds, per lane, for a candidate of the second or third kind whose record asks
//! for a test (`R & 0x3C000 == 0` and the threshold R +84 above 0); for every other candidate
//! the body's decision stands:
//! - third kind only, the face rule of the title's own alpha pass: no commit where R bit 9 is
//!   set, nor on the triangle's back face unless R bit 8 (two-sided) is set;
//! - the triangle's three vertex numbers from the geometry buffer R +12 names (the
//!   primitive's word: three 7-bit places in its cluster's list of 16-bit numbers), in the
//!   order R +4 bit 6 gives;
//! - each vertex's texture coordinate from the buffer R +16 names (its stream word says two
//!   floats, or two signed 16-bit fractions times a scale), taken at the candidate's
//!   barycentrics, times and plus R +68..+83, into 0..1;
//! - one sample of level 0 of the texture R +52 names, with the body's own sampler: the
//!   candidate commits where the alpha is at least the threshold, and not otherwise.
//!
//! So a kind-3 cut-out loses the shadow of its see-through texels, and a cut-out of another
//! kind gains the shadow of its solid ones. The buffers and the texture are views the lane
//! picks from the view heap by the record's words (raw views, each begun as the host's table
//! of view shifts says, [`super::shader::SLOT_SHIFTS`]).
//!
//! Not made, as in the files: the local lights' second test (R bit 18, a palette of their
//! pass) and their rise of the level with the ray's length.

use crate::emit::shader::{SLOT_SHIFTS, SLOT_STRIDES_COUNT, Shader};
use super::{Attr, Bin, Cast, Term, V, pred};

/// The bytes of a material record.
pub(super) const RECORD_BYTES: u32 = 116;
/// The low bits of an instance's contribution that number its first record.
pub(super) const CONTRIBUTION_BITS: u32 = 0x3FFF;

/// Record +0: the kind in the low three bits (3 commits whole), two-sided, never counted,
/// and the bits under which the title makes no alpha test.
const KIND_BITS: u32 = 7;
const KIND_WHOLE: u32 = 3;
const TWO_SIDED: u32 = 1 << 8;
const NEVER: u32 = 1 << 9;
const NO_TEST: u32 = 0x3C000;
/// Record +4: the body's first path, and the corners' order.
const OWN_TEXTURE: u32 = 1 << 5;
const SWAPPED_BIT: u32 = 6;
/// Record offsets: geometry view, coordinate view, texture view, the coordinate's scale and
/// offset (four floats), the threshold.
const AT_GEOMETRY: u32 = 12;
const AT_COORDS: u32 = 16;
const AT_TEXTURE: u32 = 52;
const AT_FIT: u32 = 68;
const AT_THRESHOLD: u32 = 84;
/// The bits of a record's word that are a view heap slot.
const SLOT_BITS: u32 = 0x07FF_FFFF;
/// The coordinate buffer: its stream word, and the scale of 16-bit coordinates.
const AT_STREAM: u32 = 12;
const AT_SCALE: u32 = 124;
/// The largest byte offset a load is given (as `Shader::op` holds every buffer offset).
const MOST: u32 = 0x7fff_ffc0;

/// What the test reads of the program and of the query's candidate.
pub(super) struct Inputs {
    /// The records' raw view and the bytes it begins before the console's (none: 0).
    pub records: V,
    pub records_shift: Option<V>,
    /// The body's sampler.
    pub sampler: V,
    /// The candidate's instance contribution, geometry index, primitive index, barycentrics
    /// (floats) and whether it is the triangle's front face.
    pub contribution: V,
    pub geometry: V,
    pub primitive: V,
    pub bary: [V; 2],
    pub front: V,
    /// The body's own decision (a bit).
    pub decision: V,
    /// The end of the title's slots in the view heap (0: none), [`super::shader::view_title_limit`].
    pub title_limit: u32,
}

/// A raw view and its shift.
#[derive(Clone, Copy)]
struct View {
    handle: V,
    shift: Option<V>,
}

/// `off + shift`, or `off` where the sum passes 2^32 (as `Lower::shifted`).
fn shifted(s: &mut Shader, c: usize, off: V, shift: Option<V>) -> V {
    let Some(shift) = shift else { return off };
    let biased = s.m.bin(c, Bin::Add, off, shift);
    let wrapped = s.m.cmp(c, pred::IULT, biased, shift);
    s.m.select(c, wrapped, off, biased)
}

/// `n` dwords (1 to 4) from the dword that holds byte `off` of `view`, as integers.
fn words(s: &mut Shader, c: usize, view: View, off: V, n: u8) -> Vec<V> {
    let (i32t, res_ret) = (s.t.i32, s.t.res_ret);
    let most = s.m.i32(MOST);
    let off = s.op(c, "binary.i32", Attr::ReadNone, i32t, 40, &[off, most]);
    let aligned = s.m.i32(!3);
    let off = s.m.bin(c, Bin::And, off, aligned);
    let byte = shifted(s, c, off, view.shift);
    let (undef, mask, align) = (s.m.undef(i32t), s.m.i8((1u8 << n) - 1), s.m.i32(4));
    let r = s.op(c, "rawBufferLoad.f32", Attr::ReadOnly, res_ret, 139, &[view.handle, byte, undef, mask, align]);
    (0..u32::from(n))
        .map(|k| {
            let f = s.m.extract(c, r, k);
            s.m.cast(c, Cast::Bitcast, f, i32t)
        })
        .collect()
}

fn word(s: &mut Shader, c: usize, view: View, off: V) -> V {
    words(s, c, view, off, 1)[0]
}

/// The raw view the lane picks from the view heap by a record's word, with its shift from
/// the host's table.
fn picked(s: &mut Shader, c: usize, record_word: V, title_limit: u32) -> View {
    let slot = heap_slot(s, c, record_word, title_limit);
    let i32t = s.t.i32;
    // (inside the table whatever the slot, as `Lower::shift_at`)
    let last = s.m.i32(SLOT_STRIDES_COUNT - 1);
    let at = s.op(c, "binary.i32", Attr::ReadNone, i32t, 40, &[slot, last]);
    let two = s.m.i32(2);
    let byte = s.m.bin(c, Bin::Shl, at, two);
    let table = View { handle: s.root_srv_handle(SLOT_SHIFTS), shift: None };
    let shift = word(s, c, table, byte);
    // (a raw buffer; the slot is the lane's own)
    let handle = s.heap_handle(c, slot, false, true, (11, 0));
    View { handle, shift: Some(shift) }
}

/// The view heap slot a record's word names: its low 27 bits, inside the title's slots.
fn heap_slot(s: &mut Shader, c: usize, record_word: V, title_limit: u32) -> V {
    let bits = s.m.i32(SLOT_BITS);
    let slot = s.m.bin(c, Bin::And, record_word, bits);
    if title_limit == 0 {
        return slot;
    }
    let (i32t, end) = (s.t.i32, s.m.i32(title_limit));
    s.op(c, "binary.i32", Attr::ReadNone, i32t, 40, &[slot, end])
}

/// One of a cluster's 16-bit vertex numbers, at byte `at` of the geometry buffer.
fn vertex(s: &mut Shader, c: usize, geometry: View, at: V) -> V {
    let w = word(s, c, geometry, at);
    let (one, sixteen, low) = (s.m.i32(1), s.m.i32(16), s.m.i32(0xFFFF));
    let half = s.m.bin(c, Bin::LShr, at, one);
    let half = s.m.bin(c, Bin::And, half, one);
    let zero = s.m.i32(0);
    let upper = s.m.cmp(c, pred::NE, half, zero);
    let high = s.m.bin(c, Bin::LShr, w, sixteen);
    let lowv = s.m.bin(c, Bin::And, w, low);
    s.m.select(c, upper, high, lowv)
}

/// A vertex's texture coordinate at byte `at` of the coordinate buffer: two floats, or two
/// signed 16-bit fractions (not below -1) times `scale`.
fn coordinate(s: &mut Shader, c: usize, coords: View, at: V, floats: V, scale: V) -> [V; 2] {
    let f32t = s.t.f32;
    let w = words(s, c, coords, at, 2);
    let sixteen = s.m.i32(16);
    let unit = s.m.f32(32767.0f32.to_bits());
    let least = s.m.f32((-1.0f32).to_bits());
    let mut out = [w[0]; 2];
    for (k, slot) in out.iter_mut().enumerate() {
        // (the 16 bits sign-extended: up, then down)
        let half = if k == 0 { s.m.bin(c, Bin::Shl, w[0], sixteen) } else { w[0] };
        let half = s.m.bin(c, Bin::AShr, half, sixteen);
        let x = s.m.cast(c, Cast::SiToFp, half, f32t);
        let x = s.m.bin(c, Bin::SDiv, x, unit);
        let below = s.m.cmp(c, pred::OLT, x, least);
        let x = s.m.select(c, below, least, x);
        let fraction = s.m.bin(c, Bin::Mul, scale, x);
        let float = s.m.cast(c, Cast::Bitcast, w[k], f32t);
        *slot = s.m.select(c, floats, float, fraction);
    }
    out
}

/// The test, from block `c`: whether the candidate commits. Ends in a block of its own,
/// which it gives with the bit.
pub(super) fn emit(s: &mut Shader, c: usize, x: &Inputs) -> (V, usize) {
    let (i32t, f32t, res_ret) = (s.t.i32, s.t.f32, s.t.res_ret);
    let zero = s.m.i32(0);
    let records = View { handle: x.records, shift: x.records_shift };
    // The candidate's record: its first four dwords and its threshold.
    let mask = s.m.i32(CONTRIBUTION_BITS);
    let first = s.m.bin(c, Bin::And, x.contribution, mask);
    let number = s.m.bin(c, Bin::Add, first, x.geometry);
    let bytes = s.m.i32(RECORD_BYTES);
    let at = s.m.bin(c, Bin::Mul, number, bytes);
    let head = words(s, c, records, at, 4);
    let (kinds, order, geometry_word) = (head[0], head[1], head[(AT_GEOMETRY / 4) as usize]);
    let k = s.m.i32(AT_THRESHOLD);
    let off = s.m.bin(c, Bin::Add, at, k);
    let threshold = word(s, c, records, off);
    let threshold = s.m.cast(c, Cast::Bitcast, threshold, f32t);
    let bit = |s: &mut Shader, v: V, bits: u32| {
        let m = s.m.i32(bits);
        let v = s.m.bin(c, Bin::And, v, m);
        s.m.cmp(c, pred::NE, v, zero)
    };
    // Whether a test is made: not the body's first path, and a record that asks for one.
    let own = bit(s, order, OWN_TEXTURE);
    let untested = bit(s, kinds, NO_TEST);
    let fzero = s.m.f32(0);
    // (a threshold that is no number asks for none)
    let above = s.m.cmp(c, pred::OGT, threshold, fzero);
    let skip = s.m.bin(c, Bin::Or, own, untested);
    let tru = s.m.bool(true);
    let made = s.m.bin(c, Bin::Xor, skip, tru);
    let made = s.m.bin(c, Bin::And, made, above);
    // The third path's face rule.
    let m = s.m.i32(KIND_BITS);
    let kind = s.m.bin(c, Bin::And, kinds, m);
    let three = s.m.i32(KIND_WHOLE);
    let other = s.m.cmp(c, pred::NE, kind, three);
    let never = bit(s, kinds, NEVER);
    let two_sided = bit(s, kinds, TWO_SIDED);
    let back = s.m.bin(c, Bin::Xor, x.front, tru);
    let one_sided = s.m.bin(c, Bin::Xor, two_sided, tru);
    let hidden = s.m.bin(c, Bin::And, back, one_sided);
    let out = s.m.bin(c, Bin::Or, never, hidden);
    let out = s.m.bin(c, Bin::And, other, out);
    let counted = s.m.bin(c, Bin::Xor, out, tru);
    let sampled = s.m.bin(c, Bin::And, made, counted);
    let (t, join) = (s.m.new_block(), s.m.new_block());
    s.m.terminate(c, Term::CondBr(sampled, t, join));

    // The triangle's vertex numbers: the primitive's word p of the geometry buffer, whose
    // cluster header (two dwords at 12 + (p >> 17 & 0x7FF0)) places the cluster's list.
    let geometry = picked(s, t, geometry_word, x.title_limit);
    let heads = words(s, t, geometry, zero, 2);
    let (four, two, one) = (s.m.i32(4), s.m.i32(2), s.m.i32(1));
    let places = s.m.bin(t, Bin::Shl, heads[0], four);
    let m = s.m.i32(0x1F_FFF0);
    let places = s.m.bin(t, Bin::And, places, m);
    let twelve = s.m.i32(12);
    let places = s.m.bin(t, Bin::Or, places, twelve);
    let p = s.m.bin(t, Bin::Shl, x.primitive, two);
    let p = s.m.bin(t, Bin::Add, p, places);
    let p = word(s, t, geometry, p);
    let seventeen = s.m.i32(17);
    let cluster = s.m.bin(t, Bin::LShr, p, seventeen);
    let m = s.m.i32(0x7FF0);
    let cluster = s.m.bin(t, Bin::And, cluster, m);
    let cluster = s.m.bin(t, Bin::Add, cluster, twelve);
    let header = words(s, t, geometry, cluster, 2);
    let list = s.m.bin(t, Bin::Shl, heads[1], two);
    let list = s.m.bin(t, Bin::Add, places, list);
    let high = s.m.bin(t, Bin::Shl, header[0], two);
    let m = s.m.i32(0x1_0000);
    let high = s.m.bin(t, Bin::And, high, m);
    let m = s.m.i32(0xFFFF);
    let low = s.m.bin(t, Bin::And, header[1], m);
    let first = s.m.bin(t, Bin::Or, high, low);
    let first = s.m.bin(t, Bin::Shl, first, one);
    let list = s.m.bin(t, Bin::Add, list, first);
    let place = s.m.i32(0xFE);
    let mut corners = [zero; 3];
    for (k, corner) in corners.iter_mut().enumerate() {
        // (the three 7-bit places, each doubled: bytes into the list)
        let at = match k {
            0 => s.m.bin(t, Bin::Shl, p, one),
            1 => {
                let n = s.m.i32(6);
                s.m.bin(t, Bin::LShr, p, n)
            }
            _ => {
                let n = s.m.i32(13);
                s.m.bin(t, Bin::LShr, p, n)
            }
        };
        let at = s.m.bin(t, Bin::And, at, place);
        let at = s.m.bin(t, Bin::Add, list, at);
        *corner = vertex(s, t, geometry, at);
    }
    let n = s.m.i32(SWAPPED_BIT);
    let swapped = s.m.bin(t, Bin::LShr, order, n);
    let swapped = s.m.bin(t, Bin::And, swapped, one);
    let swapped = s.m.cmp(t, pred::NE, swapped, zero);
    let ends = [s.m.select(t, swapped, corners[2], corners[0]), corners[1], s.m.select(t, swapped, corners[0], corners[2])];

    // Their coordinates, by the stream word of the coordinate buffer.
    let k = s.m.i32(AT_COORDS);
    let off = s.m.bin(t, Bin::Add, at, k);
    let coords_word = word(s, t, records, off);
    let coords = picked(s, t, coords_word, x.title_limit);
    let k = s.m.i32(AT_STREAM);
    let stream = word(s, t, coords, k);
    let m = s.m.i32(15);
    let format = s.m.bin(t, Bin::And, stream, m);
    let floats = s.m.cmp(t, pred::EQ, format, two);
    let three = s.m.i32(3);
    let stride = s.m.bin(t, Bin::LShr, stream, three);
    let m = s.m.i32(60);
    let stride = s.m.bin(t, Bin::And, stride, m);
    let seven = s.m.i32(7);
    let begin = s.m.bin(t, Bin::LShr, stream, seven);
    let m = s.m.i32(0x1FF_FFFC);
    let begin = s.m.bin(t, Bin::And, begin, m);
    let k = s.m.i32(AT_SCALE);
    let scale = word(s, t, coords, k);
    let scale = s.m.cast(t, Cast::Bitcast, scale, f32t);
    let m = s.m.i32(0xFF_FFFF);
    let uv: Vec<[V; 2]> = ends
        .iter()
        .map(|&v| {
            let v = s.m.bin(t, Bin::And, v, m);
            let at = s.m.bin(t, Bin::Mul, v, stride);
            let at = s.m.bin(t, Bin::Add, at, begin);
            coordinate(s, t, coords, at, floats, scale)
        })
        .collect();

    // The candidate's coordinate (the weights 1 - i - j, i, j), through the record's scale
    // and offset, into 0..1.
    let fone = s.m.f32(1.0f32.to_bits());
    let w1 = s.m.bin(t, Bin::Sub, fone, x.bary[0]);
    let w0 = s.m.bin(t, Bin::Sub, w1, x.bary[1]);
    let k = s.m.i32(AT_FIT);
    let off = s.m.bin(t, Bin::Add, at, k);
    let fit: Vec<V> = words(s, t, records, off, 4).into_iter().map(|w| s.m.cast(t, Cast::Bitcast, w, f32t)).collect();
    let mut st = [fzero; 2];
    for (k, slot) in st.iter_mut().enumerate() {
        let a = s.m.bin(t, Bin::Mul, w0, uv[0][k]);
        let b = s.m.bin(t, Bin::Mul, x.bary[0], uv[1][k]);
        let ab = s.m.bin(t, Bin::Add, a, b);
        let c2 = s.m.bin(t, Bin::Mul, x.bary[1], uv[2][k]);
        let v = s.m.bin(t, Bin::Add, c2, ab);
        let v = s.m.bin(t, Bin::Mul, fit[k], v);
        let v = s.m.bin(t, Bin::Add, v, fit[2 + k]);
        // (Round_ni: the floor)
        let floor = s.op(t, "unary.f32", Attr::ReadNone, f32t, 27, &[v]);
        *slot = s.m.bin(t, Bin::Sub, v, floor);
    }

    // The texture's alpha at level 0.
    let k = s.m.i32(AT_TEXTURE);
    let off = s.m.bin(t, Bin::Add, at, k);
    let texture_word = word(s, t, records, off);
    let slot = heap_slot(s, t, texture_word, x.title_limit);
    // (a 2D texture of four floats; the slot is the lane's own)
    let texture = s.heap_handle(t, slot, false, true, (2, 0x409));
    let (fu, iu) = (s.m.undef(f32t), s.m.undef(i32t));
    let args = [texture, x.sampler, st[0], st[1], fu, fu, zero, zero, iu, fzero];
    let texel = s.op(t, "sampleLevel.f32", Attr::ReadOnly, res_ret, 62, &args);
    let alpha = s.m.extract(t, texel, 3);
    let passes = s.m.cmp(t, pred::OGE, alpha, threshold);
    s.m.terminate(t, Term::Br(join));

    // Where a test is made its answer (none where the face rule left the candidate out),
    // else the body's decision.
    let i1 = s.t.i1;
    let fls = s.m.bool(false);
    let phi = s.m.phi(join, i1);
    s.m.set_phi(phi, vec![(passes, t), (fls, c)]);
    (s.m.select(join, made, phi, x.decision), join)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emit::shader::{HEAP_HANDLES, recording};
    use crate::emit::validator;

    /// A compute shader of one thread around the test: the candidate from user data (dwords
    /// 0 to 5: contribution, geometry index, primitive, two barycentrics, front face; dword
    /// 6 the body's decision), the records at `t0`, immediate sampler 0, the answer stored to
    /// `u0`. With what it emitted.
    fn shader(title_limit: u32) -> (Vec<u8>, Vec<String>) {
        recording(|| {
            let mut s = Shader::new(false);
            s.threads = Some([1, 1, 1]);
            s.user_data = 8;
            let b = s.entry;
            let (zero, one) = (s.m.i32(0), s.m.i32(1));
            let (i32t, f32t) = (s.t.i32, s.t.f32);
            let user = s.user_data_handle();
            let mut dwords = Vec::new();
            for row in [zero, one] {
                let r = s.op(b, "cbufferLoadLegacy.i32", Attr::ReadOnly, s.t.cbuf_ret, 59, &[user, row]);
                dwords.extend((0..4).map(|k| s.m.extract(b, r, k)));
            }
            let records = s.root_srv_handle(0);
            let sampler = s.sampler_handle(b, 0);
            let bary = [s.m.cast(b, Cast::Bitcast, dwords[3], f32t), s.m.cast(b, Cast::Bitcast, dwords[4], f32t)];
            let inputs = Inputs {
                records,
                records_shift: Some(dwords[7]),
                sampler,
                contribution: dwords[0],
                geometry: dwords[1],
                primitive: dwords[2],
                bary,
                front: s.m.cmp(b, pred::NE, dwords[5], zero),
                decision: s.m.cmp(b, pred::NE, dwords[6], zero),
                title_limit,
            };
            let (commits, end) = emit(&mut s, b, &inputs);
            let answer = s.m.cast(end, Cast::ZExt, commits, i32t);
            let out = s.root_uav_handle(0);
            let (undef, mask, four) = (s.m.undef(i32t), s.m.i8(1), s.m.i32(4));
            s.op(end, "rawBufferStore.i32", Attr::NoUnwind, s.t.void, 140, &[out, zero, undef, answer, undef, undef, undef, mask, four]);
            s.m.terminate(end, Term::Ret);
            s.finish()
        })
    }

    fn count(ops: &[String], name: &str) -> usize {
        ops.iter().filter(|op| op.as_str() == name).count()
    }

    /// What the test costs a candidate it samples for: one sample of level 0; the record in
    /// five loads (its first four dwords and its threshold before the choice; the coordinate
    /// view, the scale and offset, the texture after it), the geometry buffer in six (its two
    /// heads, the primitive's word, its cluster's header, three vertex numbers), the
    /// coordinate buffer in five (stream word, scale, three vertices), and each picked
    /// buffer's shift.
    #[test]
    fn one_sample_and_the_loads_of_one_triangle() {
        HEAP_HANDLES.with(|h| h.borrow_mut().clear());
        let (_, ops) = shader(0);
        assert_eq!(count(&ops, "sampleLevel.f32"), 1);
        assert_eq!(count(&ops, "rawBufferLoad.f32"), 5 + 6 + 5 + 2);
        // (no derivative in a compute program, no other texture read)
        assert!(!ops.iter().any(|op| op.starts_with("sample.") || op.starts_with("textureLoad")));
        // The geometry buffer, the coordinate buffer and the texture: views of the lane's own.
        let handles = HEAP_HANDLES.with(|h| h.borrow().clone());
        assert_eq!(handles, [(false, true); 3]);
    }

    /// Every slot a record names is held inside the title's slots where the host's heap has
    /// more than those (one more bound per picked view).
    #[test]
    fn picked_slots_stay_in_the_titles() {
        let umins = |limit: u32| count(&shader(limit).1, "binary.i32");
        assert_eq!(umins(606_782), umins(0) + 3);
    }

    /// The emitted shader passes dxil.dll's validator (where one is installed).
    #[test]
    fn the_test_validates() {
        for limit in [0, 606_782] {
            let (mut dxil, _) = shader(limit);
            assert!(!dxil.is_empty());
            #[cfg(windows)]
            {
                let explicit = validator::Validator::default_path();
                if explicit.is_some() || dilih_core::env::var_os("LARP_DXIL").is_some() {
                    let mut val = validator::Validator::load(explicit.as_deref()).expect("Windows SDK / LARP_DXIL dxil.dll validator should load");
                    val.validate(&mut dxil).expect("dxil.dll should accept the alpha test");
                }
            }
            #[cfg(not(windows))]
            if let Ok(mut val) = validator::Validator::load(None) {
                val.validate(&mut dxil).expect("dxil.dll should accept the alpha test");
            }
        }
    }

    /// The record's places and bits as the module's words give them.
    #[test]
    fn the_records_places() {
        const { assert!(AT_THRESHOLD + 4 <= RECORD_BYTES && AT_FIT + 16 == AT_THRESHOLD) };
        assert_eq!(NO_TEST, 0xF << 14);
        assert_eq!((KIND_WHOLE & KIND_BITS, TWO_SIDED, NEVER, OWN_TEXTURE), (3, 0x100, 0x200, 0x20));
        assert_eq!(SLOT_BITS, u32::MAX >> 5);
    }
}

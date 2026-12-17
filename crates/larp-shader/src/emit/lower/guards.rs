//! The guards of the pattern rules (`crate::emit::patterns`, `docs/dev/NATIVE-RULES.md`): what
//! the lowering emits at an instruction the plan of the program being lowered names. Each guard
//! is ours, made of the emitter's own operations; with no plan entered, or at an instruction the
//! plan does not name, every function here gives back what it was given, and the translation
//! is the same byte for byte. A part of `Lower` kept in its own file to keep `lower.rs` under
//! the repository's file size limit.

#[allow(clippy::wildcard_imports)]
use super::*;
use crate::emit::patterns::{self as rules, Form, Root};

impl Lower<'_> {
    /// Whether the f32 `f` is a number: not a NaN and not infinite. Tested on its bits, as
    /// [`Self::is_nan_f32`] is, so that no host folds the compare away.
    fn is_number(&mut self, f: V) -> V {
        let c = self.cur;
        let bits = self.as_int(f);
        let mask = self.s.m.i32(0x7FFF_FFFF);
        let magnitude = self.s.m.bin(c, Bin::And, bits, mask);
        let infinite = self.s.m.i32(rules::INFINITE);
        self.s.m.cmp(c, pred::IULT, magnitude, infinite)
    }

    /// Whether the f32 `f` is a number above 0: its bits are 1 to those of the greatest float.
    fn is_number_above_zero(&mut self, f: V) -> V {
        let c = self.cur;
        let bits = self.as_int(f);
        let one = self.s.m.i32(1);
        let from_one = self.s.m.bin(c, Bin::Sub, bits, one);
        let span = self.s.m.i32(rules::INFINITE - 1);
        self.s.m.cmp(c, pred::IULT, from_one, span)
    }

    /// `f`, or the float with the bits `otherwise` where `f` is no number.
    fn number_or(&mut self, f: V, otherwise: u32) -> V {
        if self.s.m.float_k(f).is_some_and(f32::is_finite) {
            return f;
        }
        let c = self.cur;
        let ok = self.is_number(f);
        let k = self.s.m.f32(otherwise);
        self.s.m.select(c, ok, f, k)
    }

    /// The result of the root, inverse root or logarithm `inst` (`op`: DXIL's unary operation)
    /// of `a` with the guard the plan has for it; none where it has none.
    pub(super) fn guarded_unary(&mut self, inst: &Inst, op: u32, a: V) -> Option<V> {
        let c = self.cur;
        let (ok, otherwise) = match (rules::form(inst)?, op) {
            (Form::Root(Root::Held), 24) => {
                rules::made(inst);
                // (DXIL's FMax, which gives the number of a number and a NaN)
                let zero = self.s.m.f32(0);
                let held = self.binary(35, a, zero);
                return Some(self.unary(24, held));
            }
            (Form::Root(Root::Safe), 24) | (Form::InverseRoot, 25) => (self.is_number_above_zero(a), 0),
            (Form::Log { least }, 23) => (self.is_number_above_zero(a), least),
            _ => return None,
        };
        rules::made(inst);
        let r = self.unary(op, a);
        let k = self.s.m.f32(otherwise);
        Some(self.s.m.select(c, ok, r, k))
    }

    /// The reciprocal `r` of `a` (`inst`) with the plan's guard: 0 unless both are numbers.
    pub(super) fn guarded_reciprocal(&mut self, inst: &Inst, a: V, r: V) -> V {
        if rules::form(inst) != Some(Form::Reciprocal) {
            return r;
        }
        rules::made(inst);
        let c = self.cur;
        let (of, to) = (self.is_number(a), self.is_number(r));
        let ok = self.s.m.bin(c, Bin::And, of, to);
        let zero = self.s.m.f32(0);
        self.s.m.select(c, ok, r, zero)
    }

    /// The two terms of the `v_add_f32` `inst` with the plan's guard: the term a logarithm's
    /// sum names, or the own term of a sum over the wave's first add, 0 where no number.
    pub(super) fn guarded_addends(&mut self, inst: &Inst, a: V, b: V) -> (V, V) {
        let form = rules::form(inst);
        if form.is_some() {
            rules::made(inst);
        }
        match form {
            Some(Form::Addend { term: 0 }) => (self.number_or(a, 0), b),
            // (a sum's first source is the other lane's term, held in [`Self::guarded_term`])
            Some(Form::Addend { .. } | Form::SumStart) => (a, self.number_or(b, 0)),
            _ => (a, b),
        }
    }

    /// The bits `x` of the register a DPP instruction `inst` reads from another lane, before
    /// the read: 0 where they are no number, if `inst` starts a sum over the wave.
    pub(super) fn guarded_term(&mut self, inst: &Inst, x: V) -> V {
        if rules::form(inst) != Some(Form::SumStart) {
            return x;
        }
        let f = self.as_float(x);
        let f = self.number_or(f, 0);
        self.as_int(f)
    }

    /// The term `arg` (a float) each lane gives a float sum over the wave that the whole-wave
    /// section starting at offset `section` leaves: 0 where it is no number, under the plan's
    /// guard.
    pub(super) fn guarded_sum_term(&mut self, section: usize, arg: V) -> V {
        if !rules::sum_term(section) {
            return arg;
        }
        rules::made_sum(section);
        self.number_or(arg, 0)
    }

        /// What a quad swizzle `inst` gives a lane: `r`, the register `x` as lane `src` holds it,
    /// or under the plan's guard the lane's own `x` where lane `src` is outside EXEC (`guard`:
    /// each lane's own EXEC bit; with none every lane is at the read).
    pub(super) fn guarded_quad_read(&mut self, inst: &Inst, guard: Option<V>, x: V, src: V, r: V, mesh_quad: bool) -> V {
        let (Some(Form::QuadOwn), Some(g)) = (rules::form(inst), guard) else {
            return r;
        };
        rules::made(inst);
        let c = self.cur;
        let own = self.s.m.cast(c, Cast::ZExt, g, self.s.t.i32);
        let there = if mesh_quad { self.quad_pick(own, src) } else { self.read_lane(own, src) };
        let zero = self.s.m.i32(0);
        let there = self.s.m.cmp(c, pred::NE, there, zero);
        self.s.m.select(c, there, r, x)
    }

    /// The byte of its descriptor table the descriptor `src` is loaded from, where every way
    /// to it loads it from one fixed place of a table.
    fn table_byte(&self, src: &Source) -> Option<u32> {
        let mut at = None;
        for leaf in src.leaves() {
            let Source::Loaded { load, first } = leaf else {
                return None;
            };
            let a = self.scalar.get(load)?;
            if a.dynamic.is_some() || self.x.native.layout.get(a.param)?.root != RootType::Table {
                return None;
            }
            let byte = a.offset.wrapping_add(4 * u32::from(*first));
            if at.is_some_and(|b| b != byte) {
                return None;
            }
            at = Some(byte);
        }
        at
    }

    /// The four channels `vals` the `image_store` `inst` stores to the image with the
    /// descriptor `src`, with the plan's guard for that image: its float where no number.
    pub(super) fn guarded_store(&mut self, inst: &Inst, src: &Source, vals: Vec<V>) -> Vec<V> {
        if !rules::stores() {
            return vals;
        }
        let Some((table, otherwise)) = self.table_byte(src).and_then(|t| Some((t, rules::store(t)?))) else {
            return vals;
        };
        rules::stored(crate::emit::by_hash::current_hash(), inst.machine.offset, table);
        vals.into_iter().map(|v| self.number_or(v, otherwise)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::fastfp_tests::native;
    use super::super::{Lowered, Parts, lower};
    use crate::emit::patterns::{self as rules, Pattern, Root};
    use crate::native::{ComputeIo, HwStage, NativeProgram, ResourceType, RootParam, RootType, StageIo, UsedResource};
    use crate::{io, ir, resource, structure};

    /// The DXIL and the `dx.op`s of `native` lowered with `patterns` as its program's.
    fn lowered_program(native: &NativeProgram, patterns: &'static [Pattern]) -> (Vec<u8>, Vec<String>) {
        let p = ir::build(&native.code, native.wave64, native.vgprs).expect("ir::build");
        let st = structure::structure(&p).expect("structure");
        let res = resource::track(&p, &native.layout, native.stage, Some(&st)).expect("resource::track");
        let io = io::raise(&p, native).expect("io::raise");
        let parts = Parts { native, p: &p, st: &st, io: &io, res: &res, inputs: Vec::new(), outputs: Vec::new(), prims: Vec::new(), mesh_stride: 0 };
        rules::with(patterns, || {
            let _plan = rules::enter(0, &p);
            let (out, ops): (Lowered, _) = crate::emit::shader::recording(|| lower(&parts).expect("lower"));
            (out.dxil, ops)
        })
    }

    /// As [`lowered_program`], of the compute program that loads its four root constants into
    /// v1..v4, runs `body` and stores v1.
    fn lowered(body: &[u32], patterns: &'static [Pattern]) -> (Vec<u8>, Vec<String>) {
        lowered_program(&native(body), patterns)
    }

    fn count(ops: &[String], name: &str) -> usize {
        ops.iter().filter(|o| *o == name).count()
    }

    /// Every pattern but the stores'.
    const ALL: &[Pattern] = &[
        Pattern::Roots(Root::Held),
        Pattern::InverseRoots,
        Pattern::Reciprocals,
        Pattern::LogsOfSums { plus: K, least: 0xC2FC_0000 },
        Pattern::QuadsOwn,
        Pattern::SumsOfNumbers,
    ];
    const K: u32 = 0x3B4B_7E21;
    /// `v_sqrt_f32 v1, v2`; `v_rsq_f32 v1, v2`; `v_rcp_f32 v1, v2`; `v_rcp_iflag_f32 v1, v2`.
    const SQRT: u32 = 0x7E02_6702;
    const RSQ: u32 = 0x7E02_5D02;
    const RCP: u32 = 0x7E02_5502;
    const RCP_IFLAG: u32 = 0x7E02_5702;
    /// `v_add_f32 v2, lit(K), v2`, `v_log_f32 v1, v2`.
    const LOG_OF_SUM: [u32; 3] = [0x0604_04FF, K, 0x7E02_4F02];
    /// `v_log_f32 v1, v2`.
    const LOG: u32 = 0x7E02_4F02;

    /// With no pattern, and with every pattern that is not of its kind, an instruction is
    /// lowered as it was, byte for byte; with its own the translation differs.
    #[test]
    fn a_guard_goes_to_its_kind_alone() {
        let cases: [(&[u32], Pattern); 5] = [
            (&[SQRT], Pattern::Roots(Root::Held)),
            (&[SQRT], Pattern::Roots(Root::Safe)),
            (&[RSQ], Pattern::InverseRoots),
            (&[RCP], Pattern::Reciprocals),
            (&LOG_OF_SUM, Pattern::LogsOfSums { plus: K, least: 0xC2FC_0000 }),
        ];
        for (body, own) in cases {
            let plain = lowered(body, &[]).0;
            let others: Vec<Pattern> = ALL.iter().copied().filter(|p| std::mem::discriminant(p) != std::mem::discriminant(&own)).collect();
            let others: &'static [Pattern] = others.leak();
            assert_eq!(lowered(body, others).0, plain, "{own:?}: another kind's pattern changed it");
            let own: &'static [Pattern] = vec![own].leak();
            assert_ne!(lowered(body, own).0, plain, "{own:?}");
        }
        // Not its kind: the division's estimate, a logarithm of no such sum, a sum with another literal.
        for body in [vec![RCP_IFLAG], vec![LOG], vec![0x0604_04FF, K + 1, LOG]] {
            assert_eq!(lowered(&body, ALL).0, lowered(&body, &[]).0, "{body:x?}");
        }
    }

    /// `v_add_f32 v1, v2, v2` through DPP with the quad pattern 1, 0, 3, 2: a sum's first add.
    const SUM_START: [u32; 2] = [0x0602_04FA, 0xFF00_B102];
    /// `v_cmpx_lt_f32 0, v1` (a lane guard), then `ds_swizzle_b32 v1, v2` with the quad
    /// selectors 1, 0, 3, 2 under it; [`QUAD_UNGUARDED`] is the swizzle alone.
    const QUAD_GUARDED: [u32; 3] = [0x7C22_0280, 0xD8D4_80B1, 0x0100_0002];
    const QUAD_UNGUARDED: [u32; 2] = [0xD8D4_80B1, 0x0100_0002];

    /// The two cross-lane patterns: a sum's first add and a quad read under a lane guard take
    /// their guard from their own pattern alone; a quad read no lane guard runs under keeps
    /// its form (every lane of the quad is at the read).
    #[test]
    fn the_cross_lane_guards_go_to_their_kind_alone() {
        for (body, own) in [(&SUM_START[..], Pattern::SumsOfNumbers), (&QUAD_GUARDED[..], Pattern::QuadsOwn)] {
            let plain = lowered(body, &[]).0;
            let others: Vec<Pattern> = ALL.iter().copied().filter(|p| *p != own).collect();
            let others: &'static [Pattern] = others.leak();
            assert_eq!(lowered(body, others).0, plain, "{own:?}: another kind's pattern changed it");
            let own: &'static [Pattern] = vec![own].leak();
            assert_ne!(lowered(body, own).0, plain, "{own:?}");
        }
        assert_eq!(lowered(&QUAD_UNGUARDED, ALL).0, lowered(&QUAD_UNGUARDED, &[]).0);
    }

    /// A sum a whole-wave section leaves (one wave operation): its lanes' terms are guarded
    /// under its own pattern alone, with one `waveActiveOp` as before.
    #[test]
    fn a_sum_over_the_wave_by_its_terms() {
        let body = &crate::emit::patterns::tests::SECTION_SUM;
        let (plain, plain_ops) = lowered(body, &[]);
        assert_eq!(count(&plain_ops, "waveActiveOp.f32"), 1, "{plain_ops:?}");
        let others: &'static [Pattern] = ALL.iter().copied().filter(|p| *p != Pattern::SumsOfNumbers).collect::<Vec<_>>().leak();
        assert_eq!(lowered(body, others).0, plain);
        let (ruled, ruled_ops) = lowered(body, &[Pattern::SumsOfNumbers]);
        assert_ne!(ruled, plain);
        assert_eq!(ruled_ops, plain_ops);
    }

    /// The root held to 0: one FMax before the one root. The safe forms: the same operation
    /// as before and no other `dx.op` (a test of the source's bits picks its result or 0).
    #[test]
    fn what_each_guard_emits() {
        let (_, plain) = lowered(&[SQRT], &[]);
        let (_, held) = lowered(&[SQRT], &[Pattern::Roots(Root::Held)]);
        assert_eq!(count(&held, "binary.f32"), count(&plain, "binary.f32") + 1);
        assert_eq!(count(&held, "unary.f32"), count(&plain, "unary.f32"));
        let max = held.iter().position(|o| o == "binary.f32").expect("the FMax");
        assert!(held[max + 1..].iter().any(|o| o == "unary.f32"), "the root is taken after the FMax: {held:?}");
        for (body, pattern) in [
            (vec![SQRT], Pattern::Roots(Root::Safe)),
            (vec![RSQ], Pattern::InverseRoots),
            (vec![RCP], Pattern::Reciprocals),
            (LOG_OF_SUM.to_vec(), Pattern::LogsOfSums { plus: K, least: 0xC2FC_0000 }),
        ] {
            let pattern: &'static [Pattern] = vec![pattern].leak();
            assert_eq!(lowered(&body, pattern).1, lowered(&body, &[]).1, "{pattern:?}");
        }
    }

    /// The bit tests the guards are made of, on the floats at their edges.
    #[test]
    fn numbers_by_their_bits() {
        for (x, number, above) in [
            (0.0f32, true, false),
            (-0.0, true, false),
            (f32::from_bits(1), true, true),
            (f32::MIN_POSITIVE, true, true),
            (1.0, true, true),
            (f32::MAX, true, true),
            (f32::INFINITY, false, false),
            (f32::NAN, false, false),
            (f32::from_bits(0xFFC0_0000), false, false),
            (-f32::from_bits(1), true, false),
            (-1.0, true, false),
            (f32::MIN, true, false),
            (f32::NEG_INFINITY, false, false),
        ] {
            assert_eq!(rules::is_number(x.to_bits()), number, "{x}");
            assert_eq!(rules::is_number_above_zero(x.to_bits()), above, "{x}");
            assert_eq!(number, x.is_finite(), "{x}");
            assert_eq!(above, x.is_finite() && x > 0.0, "{x}");
        }
    }

    const fn s_mov_b32(sdst: u8, src0: u8) -> u32 {
        0xBE80_0000 | (sdst as u32) << 16 | 0x03 << 8 | src0 as u32
    }

    /// `s_load_dwordx4` (`x8`: `s_load_dwordx8`) of `dst` from `base` at byte `at`.
    const fn s_load(x8: bool, dst: u8, base: u8, at: u32) -> [u32; 2] {
        [0x3D << 26 | (if x8 { 0x03 } else { 0x02 }) << 18 | (dst as u32) << 6 | (base as u32 >> 1), 125 << 25 | at]
    }

    /// A compute program that loads its four root constants into v1..v4 and stores them as a
    /// texel at (v5, v6) = (0, 0) of the 2D image whose descriptor is at byte `at` of the
    /// table in s6, then v1 to the buffer of the table in s4.
    fn storing(at: u32) -> NativeProgram {
        let mut words = vec![s_mov_b32(5, 0x80), s_mov_b32(7, 0x80)];
        words.extend(s_load(false, 8, 4, 0));
        words.extend(s_load(true, 16, 6, at));
        // v_mov_b32 v1..v4, s0..s3; v_mov_b32 v5, 0; v_mov_b32 v6, 0
        words.extend((0..4u32).map(|i| 0x7E00_0200 | (i + 1) << 17 | i));
        words.extend([0x7E0A_0280, 0x7E0C_0280]);
        // image_store v[1:4], v[5:6], s[16:23] (2D, every channel)
        words.extend([0x3C << 26 | 0x08 << 18 | 0xF << 8 | 1 << 3, (16 >> 2) << 16 | 1 << 8 | 5]);
        // buffer_store_dword v1, off, s[8:11], 0
        words.extend([0xE070_0000, 0x8002_0100, 0xBF81_0000]);
        let row = |root, user_data, slot| RootParam { root, table_offset_dwords: 0, sgprs: if root == RootType::Constants { 4 } else { 1 }, base_register: 0, user_data, slot };
        let used = |dwords, table_offset_dwords, user_data, slot| UsedResource {
            kind: ResourceType::Uav,
            root: RootType::Table,
            table_offset_dwords,
            lower_bound: 0,
            stride: 0,
            dwords,
            user_data,
            slot,
        };
        NativeProgram {
            stage: HwStage::Cs,
            wave64: false,
            vgprs: 8,
            layout: vec![row(RootType::Constants, 0, 0), row(RootType::Table, 4, 1), row(RootType::Table, 6, 2)],
            used: vec![used(4, 0, 4, 1), used(8, at / 4, 6, 2)],
            io: StageIo::Cs(ComputeIo { rsrc2: 7 << 1, threads: [1, 1, 1] }),
            code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
            postfx: Vec::new(),
        }
    }

    /// A store to the image a rule names stores numbers only; a store to an image at another
    /// place of the table, and every store without the rule, is as it was.
    #[test]
    fn a_store_to_the_named_image_alone() {
        const RULE: &[Pattern] = &[Pattern::StoresOfNumbers { table: 0x40, otherwise: 0x3F80_0000 }];
        let (plain, plain_ops) = lowered_program(&storing(0x40), &[]);
        let (ruled, ruled_ops) = lowered_program(&storing(0x40), RULE);
        assert_ne!(ruled, plain);
        assert_eq!(ruled_ops, plain_ops, "the same operations: the channels are picked by tests of their bits");
        assert_eq!(lowered_program(&storing(0x40), ALL).0, plain);
        let elsewhere = storing(0x60);
        assert_eq!(lowered_program(&elsewhere, RULE).0, lowered_program(&elsewhere, &[]).0);
    }
}

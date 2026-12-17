//! Per-pass time and module-size counters (`LARP_PASS_STATS=1`, a development switch, off):
//! what each pass of the pipeline took and what it left of the module, so a pass can be
//! judged by counts over a corpus before any game run. Not part of the translation: the
//! counters read the module between passes and change nothing ([`measure`] gives the bytes
//! [`Pipeline::run`] gives).
//!
//! With the switch on, every translation of the process adds to one table
//! ([`crate::emit::pass_stats`]: its text, for whoever reports it); [`measure`] gives one
//! program's own.

use std::sync::Mutex;
use std::time::Duration;

use super::super::{Module, Op, Term, V, for_each_operand};
use super::{Cx, Pass, Pipeline};

/// The counters' names, in [`Size`]'s order.
pub(crate) const COUNTERS: [&str; 8] = ["insts", "blocks", "branches", "selects", "loads", "samples", "calls", "load-chain"];

/// The size of a module's reached code: instructions (joins among them), blocks, two-way
/// branches, selects, loads (memory, raw, typed and constant buffer, texture), texture
/// samples and gathers, calls of every kind, and the longest chain of loads each of which
/// reads at what the one before it gave (through any arithmetic; a loop's back edge is not
/// followed).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Size(pub [u64; 8]);

impl Size {
    pub(crate) fn of(m: &Module) -> Self {
        let mut n = [0u64; 8];
        let kinds: Vec<(bool, bool)> = m
            .funcs
            .iter()
            .map(|f| {
                let op = f.name.strip_prefix("dx.op.").unwrap_or("");
                let load = ["rawBufferLoad", "bufferLoad", "textureLoad", "cbufferLoad"].iter().any(|p| op.starts_with(p));
                (load, op.starts_with("sample") || op.starts_with("textureGather"))
            })
            .collect();
        let mut depth = vec![0u32; m.insts.len()];
        for (b, _) in m.reached().iter().enumerate().filter(|(_, r)| **r) {
            let block = &m.blocks[b];
            n[1] += 1;
            n[2] += u64::from(matches!(block.term, Some(Term::CondBr(..))));
            for &i in block.phis.iter().chain(&block.body) {
                let op = &m.insts[i as usize].op;
                let (load, sample) = match op {
                    Op::Load(_) => (true, false),
                    Op::Call(f, _) => kinds[*f as usize],
                    _ => (false, false),
                };
                n[0] += 1;
                n[3] += u64::from(matches!(op, Op::Select(..)));
                n[4] += u64::from(load);
                n[5] += u64::from(sample);
                n[6] += u64::from(matches!(op, Op::Call(..)));
                let mut d = 0;
                for_each_operand(op, |v| {
                    if let V::Inst(j) = v {
                        d = d.max(depth[j as usize]);
                    }
                });
                depth[i as usize] = d + u32::from(load);
                n[7] = n[7].max(u64::from(depth[i as usize]));
            }
        }
        Self(n)
    }
}

/// One pass's share of a [`Report`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct PassRow {
    pub name: &'static str,
    /// Times it ran (a pass of the rounds: once a round), and times it reported a change.
    pub runs: u64,
    pub changed: u64,
    pub time: Duration,
    /// The counters after its runs less before them, summed ([`COUNTERS`]' order; of
    /// `load-chain`, the sum of the programs' changes).
    pub delta: [i64; 8],
}

/// What a pipeline did: over one program ([`measure`]) or over every program of the process.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Report {
    pub programs: u64,
    /// The sizes before and after the pipeline, summed over the programs.
    pub before: Size,
    pub after: Size,
    /// The passes in the order they first ran.
    pub passes: Vec<PassRow>,
}

impl Report {
    pub(crate) fn add(&mut self, other: &Self) {
        self.programs += other.programs;
        for k in 0..8 {
            self.before.0[k] += other.before.0[k];
            self.after.0[k] += other.after.0[k];
        }
        for row in &other.passes {
            let at = self.passes.iter().position(|r| r.name == row.name).unwrap_or_else(|| {
                self.passes.push(PassRow { name: row.name, ..PassRow::default() });
                self.passes.len() - 1
            });
            let mine = &mut self.passes[at];
            mine.runs += row.runs;
            mine.changed += row.changed;
            mine.time += row.time;
            for k in 0..8 {
                mine.delta[k] += row.delta[k];
            }
        }
    }

    /// The table as text: a line of the sizes before and after, then a line a pass.
    pub(crate) fn text(&self) -> String {
        let mut out = format!("clean-up passes over {} programs\n{:<14}{:>7}{:>8}{:>9}", self.programs, "", "runs", "changed", "ms");
        for name in COUNTERS {
            out += &format!("{name:>11}");
        }
        for (name, size) in [("before", &self.before), ("after", &self.after)] {
            out += &format!("\n{name:<14}{:>24}", "");
            for n in size.0 {
                out += &format!("{n:>11}");
            }
        }
        for row in &self.passes {
            out += &format!("\n{:<14}{:>7}{:>8}{:>9.2}", row.name, row.runs, row.changed, row.time.as_secs_f64() * 1e3);
            for d in row.delta {
                out += &format!("{d:>+11}");
            }
        }
        out
    }
}

/// Runs `pipeline` over `m` as [`Pipeline::run`] does, counted.
pub(crate) fn measure(pipeline: &Pipeline, m: &mut Module, cx: &Cx<'_>) -> Report {
    let before = Size::of(m);
    let mut last = before;
    let mut passes: Vec<PassRow> = Vec::new();
    pipeline.run(
        m,
        cx,
        Some(&mut |p: &'static Pass, changed: bool, time: Duration, m: &Module| {
            let now = Size::of(m);
            let at = passes.iter().position(|r| r.name == p.name).unwrap_or_else(|| {
                passes.push(PassRow { name: p.name, ..PassRow::default() });
                passes.len() - 1
            });
            let row = &mut passes[at];
            row.runs += 1;
            row.changed += u64::from(changed);
            row.time += time;
            for k in 0..8 {
                row.delta[k] += now.0[k] as i64 - last.0[k] as i64;
            }
            last = now;
        }),
    );
    Report { programs: 1, before, after: last, passes }
}

static TOTAL: Mutex<Option<Report>> = Mutex::new(None);

/// `LARP_PASS_STATS=1`: every translation is measured ([`record`]). Read once.
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| dilih_core::switch::on("LARP_PASS_STATS"))
}

/// Adds one program's report to the process's.
pub(crate) fn record(report: &Report) {
    TOTAL.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Report::default).add(report);
}

/// The process's table so far ([`Report::text`]), if anything was measured.
pub(crate) fn total() -> Option<String> {
    TOTAL.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(Report::text)
}

#[cfg(test)]
mod tests {
    use super::super::super::opt::{DEFAULT, OptContext, VODKA, random_program, tests::build_random_module};
    use super::super::Selection;
    use super::*;

    /// Measuring changes no byte, the passes' changes add up to the pipeline's, and the
    /// default passes shrink the corpus. `-- --nocapture` shows the table.
    #[test]
    fn measuring_changes_nothing_and_the_deltas_add_up() {
        let sel = Selection { mask: DEFAULT | VODKA, d2: true, lmb: 0 };
        let pipeline = Pipeline::build(&sel);
        let ctx = OptContext { is_compute: true, threads: Some([64, 1, 1]), wave_size: Some(32), host_wave: 32, ..OptContext::default() };
        let cx = Cx { mask: sel.mask, lmb: sel.lmb, wave32: true, ctx: &ctx };
        let mut total = Report::default();
        for seed in 0..50u64 {
            for make in [build_random_module as fn(u64) -> Module, random_program] {
                let (mut plain, mut counted) = (make(seed + 1), make(seed + 1));
                pipeline.run(&mut plain, &cx, None);
                let report = measure(&pipeline, &mut counted, &cx);
                assert_eq!(plain.write(), counted.write(), "seed {seed}");
                assert_eq!(report.after, Size::of(&counted));
                for k in 0..8 {
                    let sum: i64 = report.passes.iter().map(|r| r.delta[k]).sum();
                    assert_eq!(sum, report.after.0[k] as i64 - report.before.0[k] as i64, "{} of seed {seed}", COUNTERS[k]);
                }
                total.add(&report);
            }
        }
        println!("{}", total.text());
        assert_eq!(total.programs, 100);
        assert!(total.after.0[0] < total.before.0[0], "the default passes leave fewer instructions");
        assert!(total.passes.iter().any(|r| r.name == "merge" && r.runs >= 100 && r.changed > 0));
        assert_eq!(total.text().lines().count(), 4 + total.passes.len());
    }

    #[test]
    fn a_chain_of_loads_is_counted_by_its_length() {
        let mut m = Module::default();
        let (void, i32t) = (m.void(), m.int(32));
        let main_ty = m.func_ty(void, vec![]);
        m.ptr(main_ty);
        m.function("main", main_ty, None, true);
        let b = m.new_block();
        let arr = m.array(64, i32t);
        let table = m.global("lds", arr, 3);
        // table[table[table[0]] + 1], and one read beside the chain.
        let zero = m.i32(0);
        let one = m.i32(1);
        let p0 = m.element(b, table, zero);
        let first = m.load(b, p0);
        let p1 = m.element(b, table, first);
        let second = m.load(b, p1);
        let next = m.bin(b, super::super::super::Bin::Add, second, one);
        let p2 = m.element(b, table, next);
        let third = m.load(b, p2);
        let beside = m.load(b, p0);
        let pick = m.cmp(b, super::super::super::pred::NE, third, beside);
        let v = m.select(b, pick, third, beside);
        m.store(b, p0, v);
        m.terminate(b, Term::Ret);
        // insts: 3 addresses, 4 loads, add, compare, select, store.
        assert_eq!(Size::of(&m), Size([11, 1, 0, 1, 4, 0, 0, 3]));
    }
}

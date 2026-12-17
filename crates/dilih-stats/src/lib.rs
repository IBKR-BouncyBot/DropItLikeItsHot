//! Counters, meters and run records of the dilih engine.
//!
//! Empty for now. This crate takes over the measuring side that is spread
//! over `larp-gpu` and `larp-tracy` today:
//!
//! * registered counters and one per-frame meter, so every periodic line
//!   divides by the frames of its own period;
//! * the card's time by kind, by pass and by program, written where a
//!   grader can read it;
//! * one record per run: the build, the switch snapshot and the rows above;
//! * the optional profiler zones.
//!
//! It may depend on `dilih-core` only.

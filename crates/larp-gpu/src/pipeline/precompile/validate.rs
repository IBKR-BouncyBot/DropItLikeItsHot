//! `larp precompile --validate` (a development check): the translation of every shader
//! container in the game's files, made now or read from the shader cache, is given to the DXIL
//! validator (`dxil.dll`: `larp_shader::emit::validator`, `LARP_DXIL` names it), as the
//! translator gave it, before any replacement. A translation the validator refuses is said with its program's hash, and the
//! precompile's last lines say how many were validated and how many refused. The game never
//! validates: its translations carry the container hash the translator computes.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

use larp_shader::emit::validator::Validator;

/// Set by `--validate`.
pub static ON: AtomicBool = AtomicBool::new(false);

/// Validated, refused, not validated (no validator on this thread); then the same of compute
/// programs alone.
static COUNTS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

thread_local! {
    /// This thread's validator, loaded on first use (`None`: it does not load).
    static VALIDATOR: RefCell<Option<Option<Validator>>> = const { RefCell::new(None) };
}

/// With `--validate`: the translation `dxil` of the program `who` names (`compute`: a compute
/// program) validated and counted.
pub(crate) fn check(dxil: &[u8], compute: bool, who: impl FnOnce() -> String) {
    if !ON.load(Relaxed) || dxil.is_empty() {
        return;
    }
    let result = VALIDATOR.with_borrow_mut(|v| {
        let v = v.get_or_insert_with(|| {
            Validator::load(Validator::default_path().as_deref())
                .inspect_err(|e| tracing::warn!("precompile --validate: no DXIL validator ({e}; LARP_DXIL names dxil.dll)"))
                .ok()
        });
        // (the validator signs the container in place: a copy)
        v.as_mut().map(|v| v.validate(&mut dxil.to_vec()))
    });
    let counted = match result {
        None => 2,
        Some(Ok(())) => 0,
        Some(Err(e)) => {
            let first: String = e.lines().take(4).collect::<Vec<_>>().join(" | ");
            tracing::warn!("precompile --validate: the DXIL validator refuses the translation of {}: {first}", who());
            1
        }
    };
    COUNTS[counted].fetch_add(1, Relaxed);
    if compute {
        COUNTS[3 + counted].fetch_add(1, Relaxed);
    }
}

/// With `--validate`: the counts, for the precompile's last lines.
pub fn summary() -> Option<String> {
    let n = |i: usize| COUNTS[i].load(Relaxed);
    ON.load(Relaxed).then(|| {
        format!(
            "precompile --validate: translations validated={} refused by the validator={} not validated={}; of compute \
             programs: validated={} refused={} not validated={}",
            n(0),
            n(1),
            n(2),
            n(3),
            n(4),
            n(5)
        )
    })
}

//! On/off switches read from the environment.
//!
//! The words: `1`, `on`, `true` and `yes` turn a switch on; `0`, `off`,
//! `false`, `no` and an empty value turn it off. Case is ignored, and so is
//! surrounding whitespace, which cmd keeps: `set LARP_X=0 && ...` stores
//! `"0 "`. Any other value turns the switch on, with a warning (once a run).
//!
//! The reading and the words are `dilih_core::switch`'s, which every on/off
//! switch of the registry takes; `DILIH_<ID>` is read for `LARP_<ID>` there.

pub use dilih_core::switch::{value_on, value_on_by_default};

/// Read the switch `name` from the environment: off when unset or an off
/// word, on for an on word, and on with a warning for any other value. Each
/// call reads the variable again, so a caller that needs a fixed answer
/// caches it.
pub fn on(name: &str) -> bool {
    value_on(name, dilih_core::env::var_os(name).as_deref())
}

/// Read a switch that is on by default: on when unset, else as [`on`] reads
/// it (`0`, `off`, `false`, `no` or an empty value turn it off).
pub fn on_by_default(name: &str) -> bool {
    value_on_by_default(name, dilih_core::env::var_os(name).as_deref())
}

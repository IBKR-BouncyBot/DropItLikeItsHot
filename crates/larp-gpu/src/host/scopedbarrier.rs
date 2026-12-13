//! `LARP_SCOPED_DIFFERS_BARRIER=1` (off by default): in the compare of host
//! copies in the card's memory, the UAV barrier between the compares and the
//! in-flight fetch names the flags buffer the compares wrote and the fetch
//! reads (`work.differs`) instead of every UAV (a null resource). The copies
//! compared are read as shader resources in both and the old side is not
//! read by the fetch. The Atlas package's Loom C69B.

/// Whether `LARP_SCOPED_DIFFERS_BARRIER` is on (`1` or `on`); logged once.
pub(super) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_SCOPED_DIFFERS_BARRIER");
        if on {
            tracing::info!("LARP_SCOPED_DIFFERS_BARRIER (off by default): the card compare's fetch waits on its flags buffer only (Atlas C69B)");
        }
        on
    })
}
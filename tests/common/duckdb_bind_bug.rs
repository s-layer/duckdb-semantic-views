//! The workaround for the DuckDB engine bug behind TECH-DEBT #84, shared by
//! every differential harness that runs into it.
//!
//! DuckDB raises `INTERNAL Error: Failed to bind column reference` while
//! optimizing some `GROUP BY`s over a joined chain under a filter, for the
//! expansion and the oracle alike. It is an engine bug, not an answer, so the
//! query is re-run with the optimizer pass that trips it switched off. That
//! pass only compresses intermediate columns, so it cannot change a result.
//! Any other error is returned unchanged.
//!
//! `multi_hop_join_proptest::duckdb_group_by_bind_bug_still_present` is the
//! canary: when a DuckDB upgrade fixes the bug it fails, and this module and
//! its callers go, with #84.

/// The setting that sidesteps the bug.
pub const WORKAROUND: &str = "SET disabled_optimizers = 'compressed_materialization'";

/// Whether `msg` is the DuckDB internal error of TECH-DEBT #84.
pub fn is_bind_bug(msg: &str) -> bool {
    msg.contains("INTERNAL Error: Failed to bind column reference")
}

/// Run `attempt`. If it fails with the #84 error, switch the optimizer pass
/// off on `conn` and run it once more.
pub fn retry_without_bind_bug<T>(
    conn: &duckdb::Connection,
    mut attempt: impl FnMut() -> duckdb::Result<T>,
) -> duckdb::Result<T> {
    match attempt() {
        Err(e) if is_bind_bug(&e.to_string()) => {
            conn.execute_batch(WORKAROUND)
                .expect("disable compressed_materialization");
            attempt()
        }
        other => other,
    }
}

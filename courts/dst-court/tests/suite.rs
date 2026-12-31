//! Deterministic simulation testing over the WORTH v2 core. Each module is
//! one simulator; `WORTH_DST_SEED=<u64> cargo test --release -p dst-court
//! <simulator>` replays a single seed.
#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::as_conversions,
    clippy::panic,
    clippy::wildcard_enum_match_arm,
    clippy::print_stderr,
    reason = "simulators fail a seed by panicking with the replayable report, index the models they generate, draw sizes through literal casts, and log their coverage"
)]
mod suite {
    mod approval_revocation;
    mod authz_dst;
    mod certify;
    mod clock_dst;
    mod coverage;
    mod cross_branch_dst;
    mod derived_completeness_dst;
    mod dock_interleavings;
    mod effect_custody_dst;
    mod exec_signal_dst;
    mod governance_court;
    mod governed_home;
    mod host_session_dst;
    mod index_corpus_dst;
    mod job_admission_dst;
    mod matrix_run;
    mod merge_dst;
    mod one_job;
    mod pinned_pages_dst;
    mod plugin_certification;
    mod power_loss;
    mod ptree_dst;
    mod relational_home_dst;
    mod restore_access_dst;
    mod sso_revocation_dst;
    mod store_dst;
    mod webhook_inbox_dst;
    mod witnessed_rows_dst;

    use worth_exec::{
        issue_root_work, unbounded_budget, uncancellable_token, ExecutionRequestPolicy, Work,
    };

    /// Supply the same writer entropy when replaying a simulation or
    /// comparing two copies of its world, including across power loss.
    fn birth_key() -> worth_store::BirthKey {
        worth_store::BirthKey::new([19; 32]).expect("nonzero simulation key")
    }

    /// The work of a caller that neither bounds nor cancels its request.
    fn unbounded_work() -> Work {
        issue_root_work(
            ExecutionRequestPolicy::Serial,
            unbounded_budget(),
            uncancellable_token(),
        )
    }
}

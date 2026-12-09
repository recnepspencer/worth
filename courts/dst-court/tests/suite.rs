//! Deterministic simulation testing over the WORTH v2 core. Each module is
//! one simulator; `WORTH_DST_SEED=<u64> cargo test --release -p dst-court
//! <simulator>` replays a single seed.
mod suite {
    mod authz_dst;
    mod exec_signal_dst;
    mod merge_dst;
    mod ptree_dst;
    mod relational_home_dst;
    mod store_dst;
}

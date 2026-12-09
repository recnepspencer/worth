//! The worth-query-host suite: one binary, one module per property.

mod suite {
    mod fixture;

    mod actions_and_producers;
    mod atomic_branch_records;
    mod blob_custody;
    mod branch_authority;
    mod commit_journal;
    mod crash_recovery;
    mod disclosure_twins;
    mod error_and_firewall;
    mod field_merge;
    mod gestures_and_media;
    mod graph_and_names;
    mod history_tree;
    mod lifecycle;
    mod live_changes;
    mod lowering_refusals;
    mod query_pages;
    mod records_and_home_rows;
    mod secret_reveal;
    mod spatial_and_each_indexes;
    mod typed_batches;
    mod write_preconditions;
}

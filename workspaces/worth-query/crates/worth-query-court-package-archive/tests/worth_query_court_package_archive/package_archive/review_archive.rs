use worth_query_testkit_package_archive::facade::package_archive::archive_protocol::review_archive as court;

#[test]
fn intact_review_archive_is_deterministic_and_expected() {
    court::intact_review_archive_is_deterministic_and_expected();
}

#[test]
fn forged_and_truncated_review_archives_are_denied() {
    court::forged_and_truncated_review_archives_are_denied();
}

#[test]
fn review_delta_retains_origin_and_both_parent_edges() {
    court::review_delta_retains_origin_and_both_parent_edges();
}

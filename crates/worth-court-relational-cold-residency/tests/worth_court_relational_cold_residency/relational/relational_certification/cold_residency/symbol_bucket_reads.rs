//! Original bucket failure remains sticky and successful publication keeps its I/O bound.
use super::{symbol_bucket_preparation::relation_transaction, symbol_bucket_source::BucketRecipe};
use std::sync::atomic::Ordering;
use worth_testkit_relational::aspect_storage::publications::{
    begin_main_transaction, release_test_commit_snapshot,
};

#[test]
fn cold_symbol_publication_reads_only_touched_buckets() {
    let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host);
    let fixture = BucketRecipe::new(execution).reopen(execution);
    let committed = relation_transaction(&fixture, "member-before")
        .commit(execution, &fixture.runtime)
        .unwrap();
    let relation = super::current_publications::changed_relations(&committed)[0];
    assert!(
        relation.slot_index() > fixture.relation_floor,
        "a discarded symbol-probe draft cannot reuse its identity"
    );
    assert!(
        relation.slot_index() < fixture.relation_floor + 16,
        "retry growth uses headroom"
    );
    let mut reader = begin_main_transaction(&fixture.runtime);
    assert!(reader
        .read_relation(execution, relation)
        .unwrap()
        .effective()
        .is_some());
    assert!(
        fixture.source.reads.load(Ordering::Relaxed) < 16,
        "one root and touched buckets fit bounded headroom"
    );
    assert!(
        fixture.runtime.observe_resident_symbol_dictionary().len()
            < super::symbol_bucket_source::POPULATION / 2,
        "operation must not load the dictionary population"
    );

    release_test_commit_snapshot(&fixture.runtime, &committed);
}

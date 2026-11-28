use super::*;

#[test]
fn retained_audit_links_are_excluded_without_adjacency_reads_on_field_edit() {
    let host = serial_request();
    let execution = &ExecutionRequest::serial(&host);
    let runtime = runtime_with_policy(None, CascadeDeletePolicy::RetainDanglingForAudit);
    let index = install(&runtime, IncomingRelationAggregateOp::SumI64);
    let from = source(execution, &runtime, "source", 7);
    let live_target = ordinary_records::create_entity(execution, &runtime, "live-target");
    let retired_target = ordinary_records::create_entity(execution, &runtime, "retired-target");
    create_relation(execution, &runtime, from, live_target, "live");
    create_relation(execution, &runtime, from, retired_target, "retired");
    assert_eq!(
        observe(execution, &runtime, &main_branch(), index, live_target),
        Err(IncomingRelationAggregateDenial::AmbiguousSourceRelation)
    );
    let deleted = ordinary_records::delete_entity(execution, &runtime, retired_target);
    release_test_commit_snapshot(&runtime, &deleted);
    assert_eq!(
        observe(execution, &runtime, &main_branch(), index, live_target),
        Ok((7, 1))
    );

    let mut transaction =
        worth_testkit_relational::aspect_storage::publications::begin_main_transaction(&runtime);
    transaction
        .push_batch(
            WorkerIntentBatch::new("source-edit").push(MutationIntent::Entity(
                EntityMutationIntent::UpdateFields(UpdateEntityFieldsIntent::new(
                    from,
                    AspectFieldPatch::from_locator(locator(), AspectValue::Int64(11)),
                )),
            )),
            execution.allocation_policy(),
        )
        .unwrap();
    let proposal = transaction.validate(execution, &runtime).unwrap();
    let candidate = runtime
        .prepare_validated_proposal(execution, proposal)
        .unwrap();
    let work = candidate.prepared_index_maintenance_work().unwrap();
    assert_eq!(work.adjacency_work_units, 0);
    assert_eq!(work.cold_record_slots, 0);
    let outcome = runtime
        .publication_port()
        .compare_and_publish(execution, candidate);
    assert!(matches!(
        outcome,
        worth_relational::facade::mvcc::RelationalPublicationOutcome::Performed(_)
    ));
    assert_eq!(
        observe(execution, &runtime, &main_branch(), index, live_target),
        Ok((11, 1))
    );
}

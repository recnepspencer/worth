//! Persisted origin entries must agree with their reference, retained commitment and presence.
use super::*;
use worth_relational::facade::history::CommitId;
use worth_relational::facade::publication::AuthoredRetirementRefusal;
use worth_relational::facade::storage::{
    RelationalStorageUnavailable, RelationalStorageUnavailableCause,
};

#[test]
fn cold_readmission_refuses_a_substituted_or_dropped_entry_under_an_intact_reference() {
    let court = Court::new();
    court
        .observed
        .intact
        .cold
        .as_ref()
        .expect("intact rows readmit");
    court.expect_cold_refusal(&court.observed.substituted.cold);
    court.expect_cold_refusal(&court.observed.dropped.cold);
}

#[test]
fn warm_read_refuses_persisted_entries_its_retained_commitment_does_not_carry() {
    let court = Court::new();
    assert!(
        court.observed.warm_membership_retained,
        "the committing runtime retains the membership it just authenticated"
    );
    court
        .observed
        .intact
        .warm
        .as_ref()
        .expect("intact rows read warm");
    court.expect_warm_refusal(&court.observed.substituted.warm);
    court.expect_warm_refusal(&court.observed.dropped.warm);
}

#[test]
fn cold_readmission_refuses_a_resealed_reference_against_independent_presence() {
    let court = Court::new();
    court.expect_cold_refusal(&court.observed.resealed);
}

struct Court {
    observed: OriginEntryIntegrityForTest,
    source: EntityId,
    publication: CommitId,
}

impl Court {
    fn new() -> Self {
        let host = worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request();
        let execution = &ExecutionRequest::serial(&host);
        let (runtime, source, publication) = birth(execution, "node");
        let (substitute, substitute_source, _) = birth(execution, "substituted-node");
        assert_eq!(source, substitute_source, "both runtimes allocate alike");
        let basis = |runtime: &RelationalRuntime| {
            runtime
                .observe_branch(&runtime.main_branch_identity())
                .unwrap()
                .1
        };
        let observed = runtime
            .probe_persisted_origin_entries_for_test(
                execution,
                &basis(&runtime),
                &basis(&substitute),
                source,
            )
            .expect("both births persist one entry under the same key");
        Self {
            observed,
            source,
            publication,
        }
    }

    fn expect_cold_refusal(&self, result: &Result<(), RelationalStorageUnavailable>) {
        let Err(stop) = result else {
            panic!("readmission must authenticate persisted entries");
        };
        let RelationalStorageUnavailableCause::CorruptCurrentOwnership {
            publication,
            source,
            ..
        } = stop.cause
        else {
            panic!("expected current ownership corruption, got {stop:?}");
        };
        assert_eq!((publication, source), (self.publication, self.source));
    }

    fn expect_warm_refusal(&self, result: &Result<(), TransactionCommitError>) {
        let Err(TransactionCommitError::Publication { error, .. }) = result else {
            panic!("expected typed custody corruption, got {result:?}");
        };
        assert_eq!(
            error.authored_retirement_refusal(),
            Some(AuthoredRetirementRefusal::CorruptCurrentOwnership {
                publication: self.publication,
            })
        );
    }
}

/// One source-owned birth whose single member carries `entity_name`.
fn birth(
    execution: &ExecutionRequest<'_, '_>,
    entity_name: &str,
) -> (RelationalRuntime, EntityId, CommitId) {
    let mut runtime = registration::runtime();
    let receipt = runtime
        .prepare_initial_schema_installation()
        .unwrap()
        .install(RelationalSchemaRegistry::new())
        .unwrap();
    let (owner, installed) = receipt.issue_application_publication_owner();
    let installed = installed.with_source_scope_owned_producers([("owned".into(), KindId(1))]);
    let source = targets(&["owned-source"]);
    let mut transaction = begin_main_transaction(&runtime);
    transaction
        .push_batch(creates("author", &source), execution.allocation_policy())
        .unwrap();
    let created = transaction.commit(execution, &runtime).unwrap();
    let source = created.created_entity(&source[0]).unwrap();
    release_test_commit_snapshot(&runtime, &created);
    let output = targets(&["owned-output"]);
    let born = publish(
        &runtime,
        execution,
        &installed,
        creates("owned", &output),
        RequiredOutputPublication::Birth {
            admission: owner.admit_required_output("owned", [1; 32]),
            absence: None,
            meaning: RequiredOutputPublicationMeaning {
                implementation: RequiredOutputProducingImplementation::from_checkpoint(
                    [0x11; 16], [0x22; 32],
                )
                .unwrap(),
                family: "owned".into(),
                source_scope: source,
                source_partition: worth_foundational_identities::facade::CanonicalDigestId::new(
                    [0; 32],
                ),
                source_epoch: worth_foundational_identities::facade::CanonicalDigestId::new(
                    [1; 32],
                ),
            },
            roles: vec![RequiredOutputRoleTarget {
                role: "output".into(),
                entity_name: entity_name.into(),
                kind: KindId(1),
                posture: RequiredOutputRolePosture::Create,
                target: EntityReference::Created(output[0].clone()),
            }],
        },
    );
    release_test_commit_snapshot(&runtime, &born);
    let publication = born.commit.commit_id;
    (runtime, source, publication)
}

//! Sealed Memory WAL commits for each recorded output-publication shape.
//!
//! Every builder publishes its shape through the live admission path, so the
//! final WAL frame carries exactly what that admission recorded. A court then
//! reseals that frame after one tamper and replays it into a fresh runtime.
use super::*;
use crate::facade::content::RelationalContentAttachments;
use crate::identity::data::EntityId;
use crate::mvcc::publication::application_publication::{
    RequiredOutputPublication, RequiredOutputRolePosture, RequiredOutputRoleTarget,
};
use crate::mvcc::{
    RelationalAuthoredCoupledCandidate, RelationalAuthoredCoupledProducerAssembly,
    RelationalCoupledAssemblyFailure, RelationalCoupledProducerPosture,
};
use crate::transactions::data::{CreatedEntityRef, EntityReference};

/// One sealed WAL whose newest frame records the named publication shape.
pub(crate) struct SealedOwnedShape {
    pub(crate) medium: Arc<OwnedTestDurableMedium>,
    pub(crate) fixture: OwnedOutputFixture,
    pub(crate) published: CommitResult,
}

impl SealedOwnedShape {
    /// Reseal the newest frame after `tamper` and recover it into a fresh runtime.
    fn replay_resealed(
        &self,
        execution: &Req<'_, '_>,
        tamper: impl FnOnce(&mut crate::history::data::CanonicalCommitEnvelopeBody),
    ) -> crate::durability::data::DurabilityError {
        self.medium
            .rewrite_artifact_envelope(execution, self.published.patch_position(), tamper);
        readmitted_output(execution, &self.medium);
        let (outcome, commits) = recover_output(execution, &self.medium);
        assert_eq!(commits, 0, "a refused tail installs no replayed commit");
        expect_durability_failure(outcome.expect_err("replay must refuse the resealed shape"))
    }

    /// Replay the intact `shape`, then reseal each tamper into a fresh copy of
    /// it and require a replay refusal carrying that tamper's lineage detail.
    pub(crate) fn refuses_each(
        shape: fn(&Req<'_, '_>) -> Self,
        tampers: &[(
            &str,
            fn(&Self, &mut crate::history::data::CanonicalCommitEnvelopeBody),
        )],
    ) {
        let host = crate::test_execution_policy::serial_request();
        let execution = &Req::serial(&host);
        shape(execution).replay_intact(execution);
        for (detail, tamper) in tampers {
            let sealed = shape(execution);
            let refusal = sealed.replay_resealed(execution, |body| tamper(&sealed, body));
            assert_eq!(
                refusal.class,
                crate::durability::data::RecoveryFailureClass::ReplayFailure,
                "{detail}"
            );
            assert!(refusal.detail.contains(detail), "{detail}: {refusal:?}");
        }
    }

    /// The untampered WAL replays, so a refusal is owed to the tamper alone.
    fn replay_intact(&self, execution: &Req<'_, '_>) {
        let (outcome, commits) = recover_output(execution, &self.medium);
        outcome.expect("the recorded shape replays unchanged");
        assert!(commits > 0);
    }

    /// Restore an authored retirement of the fixture's source and its output.
    pub(crate) fn authored_restoration(execution: &Req<'_, '_>) -> Self {
        let (medium, fixture) = fixture(execution);
        let retired = fixture.retire(execution);
        let basis = test_owner_main_basis(&fixture.runtime).unwrap();
        let target = created("restored-owned-source");
        let plan = fixture
            .runtime
            .prepare_authored_source_restoration(
                execution,
                &fixture.installed,
                &basis,
                retired.commit.commit_id,
                fixture.source,
                target.clone(),
            )
            .unwrap()
            .unwrap();
        let admission = fixture
            .owner
            .admit_authored_output_retirements(plan.authorities())
            .unwrap();
        // The authored anchor recreates the retired source's exact payload.
        let anchor = create_batch(&target, "owned-source");
        let batch = plan.extend_batch(execution, anchor).unwrap();
        let published = publish_owned_output(
            execution,
            &fixture.runtime,
            &fixture.installed,
            batch,
            RequiredOutputPublication::AuthoredCascadeRestoration {
                admission,
                restoration: plan,
            },
        );
        Self::sealed(medium, fixture, published)
    }

    /// Preserve the fixture's output with an unchanged membership.
    pub(crate) fn preserve(execution: &Req<'_, '_>) -> Self {
        let (medium, fixture) = fixture(execution);
        let roles = vec![role(
            "output-0",
            fixture.output,
            RequiredOutputRolePosture::Preserve,
        )];
        let published = preserve(
            execution,
            &fixture,
            WorkerIntentBatch::new("preserve"),
            roles,
        );
        Self::sealed(medium, fixture, published)
    }

    /// Preserve the fixture's output while deleting the member that owns a
    /// dependent publication, so the producer retires that dependent.
    pub(crate) fn producer_retirement(execution: &Req<'_, '_>) -> Self {
        let (medium, fixture) = fixture(execution);
        let (_, dependent) = publish_owned_birth(
            execution,
            &fixture.runtime,
            &fixture.installed,
            &fixture.owner,
            fixture.output,
            "dependent-output",
        );
        let replacement = created("replacement-output");
        let batch = [fixture.output, dependent].into_iter().fold(
            create_batch(&replacement, "replacement-output"),
            |batch, id| {
                use crate::transactions::data::{DeleteEntityIntent, EntityMutationIntent};
                batch.push(MutationIntent::Entity(EntityMutationIntent::Delete(
                    DeleteEntityIntent { entity_id: id },
                )))
            },
        );
        let roles = vec![
            RequiredOutputRoleTarget {
                posture: RequiredOutputRolePosture::Create,
                target: EntityReference::Created(replacement),
                ..role(
                    "output-1",
                    fixture.output,
                    RequiredOutputRolePosture::Create,
                )
            },
            role(
                "output-0",
                fixture.output,
                RequiredOutputRolePosture::Retire,
            ),
            role("dependent-0", dependent, RequiredOutputRolePosture::Retire),
        ];
        let published = preserve(execution, &fixture, batch, roles);
        Self::sealed(medium, fixture, published)
    }

    /// Edit a fresh source while a coupled writer publishes its first output.
    pub(crate) fn coupled_edit(execution: &Req<'_, '_>) -> Self {
        let (medium, fixture) = fixture(execution);
        let source = create_entity(execution, &fixture.runtime, "coupled-source");
        let basis = test_owner_main_basis(&fixture.runtime).unwrap();
        let owners = fixture
            .runtime
            .readmit_edit_coupled_owners(execution, &fixture.installed, &basis, source)
            .unwrap();
        let mut transaction = test_owner_begin_transaction_for_main(&fixture.runtime);
        transaction
            .push_batch(
                update_name(source, "coupled-edit"),
                execution.allocation_policy(),
            )
            .unwrap();
        let bound = transaction
            .bind_authored_coupled_producers(&fixture.installed, owners, None)
            .unwrap();
        let writer = FirstOutput {
            fixture: &fixture,
            source,
        };
        let proposal = fixture
            .runtime
            .preparation_port()
            .prepare_authored_coupled_transaction(execution, bound, &writer)
            .unwrap()
            .unwrap()
            .validate(execution, &fixture.runtime)
            .unwrap();
        let published = perform(execution, &fixture, proposal);
        Self::sealed(medium, fixture, published)
    }

    fn sealed(
        medium: Arc<OwnedTestDurableMedium>,
        fixture: OwnedOutputFixture,
        published: CommitResult,
    ) -> Self {
        Self {
            medium,
            fixture,
            published,
        }
    }
}

fn fixture(execution: &Req<'_, '_>) -> (Arc<OwnedTestDurableMedium>, OwnedOutputFixture) {
    let medium = OwnedTestDurableMedium::new();
    let fixture = OwnedOutputFixture::publish(execution, Some(&medium));
    (medium, fixture)
}

fn preserve(
    execution: &Req<'_, '_>,
    fixture: &OwnedOutputFixture,
    batch: WorkerIntentBatch,
    roles: Vec<RequiredOutputRoleTarget>,
) -> CommitResult {
    use worth_relational_publication::internal_port::mvcc::publication::application_publication::custody::RelationalRequiredOutputPublicationFieldsPort as _;
    let previous = fixture
        .born
        .required_output_publication(&fixture.installed)
        .unwrap();
    let admission = fixture
        .owner
        .admit_required_output_succession(
            fixture.owner.admit_required_output("owned", [2; 32]),
            previous.authority(),
        )
        .unwrap();
    let meaning = previous.origin().as_ref().meaning.clone();
    let publication = RequiredOutputPublication::Preserve {
        admission,
        predecessor: previous,
        meaning,
        roles,
    };
    publish_owned_output(
        execution,
        &fixture.runtime,
        &fixture.installed,
        batch,
        publication,
    )
}

fn perform(
    execution: &Req<'_, '_>,
    fixture: &OwnedOutputFixture,
    proposal: crate::mvcc::ValidatedRelationalProposal,
) -> CommitResult {
    let runtime = &fixture.runtime;
    let candidate = runtime
        .prepare_validated_proposal(execution, proposal)
        .unwrap();
    let crate::mvcc::publication::outcome::RelationalPublicationOutcome::Performed(performed) =
        runtime
            .publication_port()
            .compare_and_publish(execution, candidate)
    else {
        panic!("the coupled edit performs")
    };
    let outcome = runtime.settle_performed_publication(performed).unwrap();
    release_test_commit_snapshot(runtime, &outcome);
    outcome
}

struct FirstOutput<'a> {
    fixture: &'a OwnedOutputFixture,
    source: EntityId,
}

impl RelationalAuthoredCoupledProducerAssembly for FirstOutput<'_> {
    fn assemble(
        &self,
        execution: &Req<'_, '_>,
        candidate: &mut RelationalAuthoredCoupledCandidate<'_>,
    ) -> Result<std::ops::ControlFlow<()>, RelationalCoupledAssemblyFailure> {
        let target = created("coupled-output");
        let admission = self.fixture.owner.admit_required_output("owned", [3; 32]);
        let mut birth = crate::mvcc::publication::application_publication::native_birth_fixture(
            admission,
            vec![target],
        );
        if let RequiredOutputPublication::Birth { meaning, .. } = &mut birth {
            meaning.source_scope = self.source;
        }
        candidate.append_publication(
            execution,
            RelationalCoupledProducerPosture::Publication(birth),
            &RelationalContentAttachments::default(),
            vec![batch_create("coupled-output")],
        )?;
        Ok(std::ops::ControlFlow::Continue(()))
    }
}

fn created(key: &str) -> CreatedEntityRef {
    CreatedEntityRef {
        partition_id: PartitionId::main(),
        kind_id: KindId(1),
        client_key: crate::symbols::data::ClientKey::raw(key),
    }
}

fn create_batch(target: &CreatedEntityRef, name: &str) -> WorkerIntentBatch {
    WorkerIntentBatch::new("owned-shape-create").push(MutationIntent::Create(CreateIntent::Entity(
        crate::transactions::data::EntitySpec {
            partition_id: target.partition_id,
            kind_id: target.kind_id,
            client_key: target.client_key.clone(),
            fields: name_field_patch(name),
        },
    )))
}

fn role(name: &str, id: EntityId, posture: RequiredOutputRolePosture) -> RequiredOutputRoleTarget {
    RequiredOutputRoleTarget {
        role: name.into(),
        entity_name: "native-unit-output".into(),
        kind: KindId(1),
        posture,
        target: EntityReference::Existing(id),
    }
}

fn update_name(id: EntityId, name: &str) -> WorkerIntentBatch {
    use crate::transactions::data::{EntityMutationIntent, UpdateEntityFieldsIntent};
    WorkerIntentBatch::new("coupled-source-edit").push(MutationIntent::Entity(
        EntityMutationIntent::UpdateFields(UpdateEntityFieldsIntent {
            entity_id: id,
            fields: name_field_patch(name).into(),
        }),
    ))
}

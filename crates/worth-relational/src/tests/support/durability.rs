use std::any::Any;
use std::sync::{Arc, Weak};

use sha2::{Digest, Sha256};
use worth_execution::{ExecutionImmutableBytes as ImmBytes, ExecutionRequest as Req};
use worth_testkit_relational::durable_medium::OwnedNativeReadSnapshot;

use super::*;
use crate::branch::RelationalBranchTransitionSequence as Seq;
use crate::durability::branch_transition_artifact::RelationalBranchTransitionArtifact as TransArt;
use crate::durability::canonical_commit_artifact::RelationalCanonicalCommitArtifact as CommitArt;
use crate::durability::data::{
    RecoveryOutcome, RecoveryVerificationMode as RecoveryMode,
    RelationalCheckpointArtifactPolicy as CheckpointPolicy,
    RelationalNativeCheckpoint as NativeCheckpoint,
};
use crate::durability::medium::{
    DurablePublicationFate as Fate, RelationalDurableColdSource as ColdSource,
    RelationalDurableMemberCustody as MemberCustody, RelationalDurableMemberLocator as MemberLoc,
    RelationalDurableMemberRetirementObservation as RetireObs,
    RelationalDurableMemberRetirementRefusal as RetireRefusal,
    RelationalDurableOwnedReadRefusal as ReadRefusal, RelationalDurableReadBounds as ReadBounds,
    RelationalDurableReadPayload as ReadPayload,
    RelationalDurableTransitionReadFailure as TransReadErr,
};
use crate::durability::published_medium::{
    CheckpointSelectionIdentity, CheckpointSelectionObservation as SelectionObs,
    OpaqueCapturedCheckpointSubject as CheckpointSubject, RelationalDurableMedium as DurableMedium,
};
use crate::durability::source_initial_inputs::{
    RelationalInitialInputsPublicationDetail as InitDetail,
    RelationalSourceInitialInputsArtifact as InitArt,
};
use crate::storage::data::RelationalStorageUnavailableCause as StorageCause;

#[path = "durability/canonical_commit_frame.rs"]
mod canonical_commit_frame;
#[path = "durability/captured_members.rs"]
mod captured_members;
#[path = "durability/external_capture.rs"]
mod external_capture;
#[path = "durability/owned_medium.rs"]
mod owned_medium;
#[path = "durability/owned_medium_attachment.rs"]
mod owned_medium_attachment;
#[path = "durability/owned_medium_tamper.rs"]
mod owned_medium_tamper;
pub(crate) use canonical_commit_frame::{
    logical_canonical_frame, logical_canonical_payload, reseal_canonical_commit_frame,
};
pub(crate) use captured_members::{
    captured_members_source, captured_members_source_with_fallback, empty_cold_source,
};
pub(crate) use external_capture::capture_checkpoint_with_source;
use owned_medium::{bounded_bytes, downcast_snapshot, map_owned_denial, OwnedMediumAttachment};
pub(crate) use owned_medium::{
    OwnedTestDurableMedium, ScriptedPublication, TestRecoverySourceRefusal,
};

pub(crate) fn expect_durability_failure(
    stop: crate::durability::data::RelationalRecoveryStop,
) -> crate::durability::data::DurabilityError {
    match stop {
        crate::durability::data::RelationalRecoveryStop::AdmissionImage(cause) => {
            panic!("expected failed durable evidence, received admission image refusal: {cause:?}")
        }
        crate::durability::data::RelationalRecoveryStop::Durability(error) => error,
        crate::durability::data::RelationalRecoveryStop::Content(cause) => {
            panic!("unexpected content refusal: {cause:?}")
        }
        crate::durability::data::RelationalRecoveryStop::Allocation(cause) => {
            panic!("expected failed durable evidence, received allocation stop: {cause:?}")
        }
        crate::durability::data::RelationalRecoveryStop::Request(cause) => {
            panic!("expected failed durable evidence, received request stop: {cause:?}")
        }
    }
}

/// Fork `branch_name` from main on a serial request of its own, as a test
/// fixture step whose request is irrelevant to the behavior under test.
pub(crate) fn create_branch_from_main(runtime: &RelationalRuntime, branch_name: &str) -> BranchId {
    let host_request = crate::test_execution_policy::serial_request();
    let execution = &Req::serial(&host_request);
    let branch_id = BranchId(branch_name.to_string());
    runtime
        .history_authority()
        .fork_branch_from(execution, branch_id.clone(), &BranchId("main".to_string()))
        .unwrap();
    branch_id
}

pub(crate) use worth_harness::facade::execution_fixture::retained_byte_owner_bill;

/// Measure counted work charged to `execution` during `operation`.
pub(crate) fn measure_counted_work<T>(
    execution: &Req<'_, '_>,
    operation: impl FnOnce() -> T,
) -> (T, u64) {
    let (value, report) = execution
        .run(worth_execution::ExecutionWorkCeiling::new(None), |_| {
            operation()
        })
        .expect("unbounded counted work measurement completes");
    (value, report.charged_work())
}

impl ColdSource for OwnedTestDurableMedium {
    fn read_member_prefix_owned(
        &self,
        request: &Req<'_, '_>,
        original: &(dyn Any + Send + Sync),
        member: MemberLoc,
        length: usize,
    ) -> Result<ImmBytes, ReadRefusal> {
        self.check_and_record_member_read(member.sha256)
            .map_err(ReadRefusal::Storage)?;
        downcast_snapshot(original)?
            .member_prefix(request, member.sha256, member.length, length)
            .map_err(map_owned_denial)
    }
    fn read_initial_inputs_owned(
        &self,
        request: &Req<'_, '_>,
        original: &(dyn Any + Send + Sync),
        limit: u64,
    ) -> Result<Option<ImmBytes>, ReadRefusal> {
        downcast_snapshot(original)?
            .initial_inputs(request, limit)
            .map_err(map_owned_denial)
    }
    fn checkpoint_read_protection(
        &self,
        request: &Req<'_, '_>,
    ) -> Result<(ReadBounds, ReadPayload), ReadRefusal> {
        let contents = self.lock();
        let snapshot = OwnedNativeReadSnapshot::capture(
            request,
            contents
                .commits
                .entries
                .iter()
                .map(|(id, b)| (*id, b.as_ref())),
            contents
                .transitions
                .entries
                .iter()
                .map(|(id, b)| (*id, b.as_ref())),
            &contents.members,
            contents.initial_inputs.as_ref().map(|a| a.as_bytes()),
        )
        .map_err(map_owned_denial)?;
        let [canonical, transitions] = snapshot.bounds();
        Ok((
            ReadBounds {
                selected_checkpoint: contents.checkpoint.is_some(),
                canonical: PatchStreamPosition(canonical),
                transitions: Seq(transitions),
            },
            snapshot,
        ))
    }
    fn checkpoint_selected_read_protection(
        &self,
        request: &Req<'_, '_>,
    ) -> Result<ReadPayload, ReadRefusal> {
        let contents = self.lock();
        OwnedNativeReadSnapshot::capture(
            request,
            std::iter::empty(),
            std::iter::empty(),
            &contents.members,
            contents.initial_inputs.as_ref().map(|a| a.as_bytes()),
        )
        .map(|original| original as ReadPayload)
        .map_err(map_owned_denial)
    }
    fn read_commit_owned(
        &self,
        request: &Req<'_, '_>,
        original: &(dyn Any + Send + Sync),
        position: PatchStreamPosition,
        limit: u64,
    ) -> Result<ImmBytes, ReadRefusal> {
        downcast_snapshot(original)?
            .canonical(request, position.0, limit)
            .map_err(map_owned_denial)
    }
    fn read_transition_owned(
        &self,
        request: &Req<'_, '_>,
        original: &(dyn Any + Send + Sync),
        sequence: Seq,
        limit: u64,
    ) -> Result<ImmBytes, ReadRefusal> {
        downcast_snapshot(original)?
            .transition(request, sequence.0, limit)
            .map_err(map_owned_denial)
    }
    fn read_member_owned(
        &self,
        request: &Req<'_, '_>,
        original: &(dyn Any + Send + Sync),
        locator: MemberLoc,
        limit: u64,
    ) -> Result<ImmBytes, ReadRefusal> {
        self.check_and_record_member_read(locator.sha256)
            .map_err(ReadRefusal::Storage)?;
        downcast_snapshot(original)?
            .member(request, locator.sha256, locator.length, limit)
            .map_err(map_owned_denial)
    }
    fn validate_member_custody_retirement(
        &self,
        original: &(dyn Any + Send + Sync),
    ) -> Result<(), RetireRefusal> {
        if original.is::<()>() || original.is::<OwnedNativeReadSnapshot>() {
            Ok(())
        } else {
            Err(RetireRefusal::ForeignCustody)
        }
    }
    fn advance_member_custody_retirement(
        &self,
        _: &Req<'_, '_>,
        original: &mut (dyn Any + Send + Sync),
    ) -> RetireObs {
        match self.validate_member_custody_retirement(original) {
            Ok(()) => RetireObs::Complete,
            Err(cause) => RetireObs::Refused(cause),
        }
    }
    fn retain_members_for_request(
        &self,
        request: &Req<'_, '_>,
        _: &[MemberLoc],
        issuer: Weak<dyn ColdSource>,
    ) -> Result<MemberCustody, ReadRefusal> {
        MemberCustody::try_new_from_source_for_request(issuer, request, || Ok(()))
    }
    fn retain_members(&self, _: &[MemberLoc]) -> Result<MemberCustody, StorageCause> {
        Ok(MemberCustody::new(()))
    }
    fn read_member(&self, locator: MemberLoc, limit: u64) -> Result<Vec<u8>, StorageCause> {
        self.check_and_record_member_read(locator.sha256)?;
        bounded_bytes(
            self.lock().members.get(locator.sha256, locator.length),
            limit,
        )
    }
    fn read_commit(
        &self,
        position: PatchStreamPosition,
        limit: u64,
    ) -> Result<Vec<u8>, StorageCause> {
        bounded_bytes(
            self.lock()
                .commits
                .entries
                .get(&position.0)
                .map(AsRef::as_ref),
            limit,
        )
    }
}

pub(crate) fn durable_runtime_for_medium(
    medium: &Arc<OwnedTestDurableMedium>,
) -> RelationalRuntime {
    durable_runtime_profile_for_medium(RelationalRuntimeProfile::CertificationCore, medium)
}
pub(crate) fn durable_runtime_profile_for_medium(
    profile: RelationalRuntimeProfile,
    medium: &Arc<OwnedTestDurableMedium>,
) -> RelationalRuntime {
    durable_runtime_schema_profile_for_medium(profile, test_schema_registry(), medium)
}
pub(crate) fn durable_runtime_schema_profile_for_medium(
    profile: RelationalRuntimeProfile,
    schema_registry: RelationalSchemaRegistry,
    medium: &Arc<OwnedTestDurableMedium>,
) -> RelationalRuntime {
    RelationalRuntimeApi::builder()
        .profile(profile)
        .schema_registry(schema_registry)
        .build_durable(medium.attachment())
        .expect("valid durable native runtime configuration")
}
pub(crate) fn capture_and_file_checkpoint(
    execution: &Req<'_, '_>,
    runtime: &RelationalRuntime,
    medium: &Arc<OwnedTestDurableMedium>,
) -> NativeCheckpoint {
    let checkpoint = runtime
        .durability_authority()
        .native_checkpoint_with_policy(
            execution,
            execution.allocation_policy(),
            CheckpointPolicy::ExternalMembers {
                current_members: &[],
                source: None,
            },
        )
        .expect("native checkpoint capture");
    medium.file_checkpoint(checkpoint.clone());
    checkpoint
}
pub(crate) fn recover_runtime_from_medium(
    execution: &Req<'_, '_>,
    recovered: &mut RelationalRuntime,
    medium: &Arc<OwnedTestDurableMedium>,
) -> RecoveryOutcome {
    let plan = medium
        .recovery_plan(
            execution,
            recovered,
            RecoveryMode::NormalRecoveryVerification,
        )
        .expect("medium-sourced recovery plan");
    recovered
        .durability_recovery()
        .recover(execution, plan)
        .expect("medium-sourced recovery")
}
impl OwnedTestDurableMedium {
    pub(crate) fn recovery_plan(
        self: &Arc<Self>,
        execution: &Req<'_, '_>,
        target: &RelationalRuntime,
        mode: RecoveryMode,
    ) -> Result<
        crate::durability::data::RecoveryPlan,
        crate::durability::data::RelationalRecoveryStop,
    > {
        target
            .durability()
            .recovery_plan_from_source(execution, self.recovery_source(), mode)
    }
}

/// A runtime whose tail holds one source-scope-owned Birth, that Birth's
/// commit, and an empty runtime over the same schema to recover it into.
pub(crate) fn owned_birth_tail(
    execution: &Req<'_, '_>,
) -> (
    RelationalRuntime,
    crate::history::data::CommitId,
    RelationalRuntime,
) {
    use crate::mvcc::publication::application_publication::*;
    use crate::schema::current_publication_ownership::register_current_publication_storage;
    let registry = runtime_with_test_schema().config().schema.registry.clone();
    let (schema, version) = registry.authoritative_schema_basis().unwrap().unwrap();
    let registry = register_current_publication_storage(registry, &schema, version).unwrap();
    let fresh = || {
        let builder = crate::facade::runtime::RelationalRuntimeApi::builder();
        let mut runtime = builder.schema_registry(registry.clone()).build().unwrap();
        let installation = runtime.prepare_initial_schema_installation().unwrap();
        let receipt = installation.install(crate::schema::data::RelationalSchemaRegistry::new());
        (runtime, receipt.unwrap())
    };
    let (runtime, receipt) = fresh();
    let (owner, installed) = receipt.issue_application_publication_owner();
    let installed = installed.with_source_scope_owned_producers([("owned".to_owned(), KindId(1))]);
    let source = create_entity(execution, &runtime, "owned-source");
    let key = crate::symbols::data::ClientKey::raw("owned-output");
    let target = crate::transactions::data::CreatedEntityRef {
        partition_id: PartitionId::main(),
        kind_id: KindId(1),
        client_key: key,
    };
    let admission = owner.admit_required_output("owned", [1; 32]);
    let mut birth = native_birth_fixture(admission, vec![target]);
    if let RequiredOutputPublication::Birth { meaning, .. } = &mut birth {
        meaning.source_scope = source;
    }
    let mut transaction = test_owner_begin_transaction_for_main(&runtime);
    let batch = batch_create("owned-output");
    transaction
        .push_batch(batch, execution.allocation_policy())
        .unwrap();
    let proposal = transaction.validate(execution, &runtime).unwrap();
    let proposal = proposal
        .bind_required_output_publication(&installed, birth)
        .unwrap();
    let candidate = runtime
        .prepare_validated_proposal(execution, proposal)
        .unwrap();
    let crate::mvcc::publication::outcome::RelationalPublicationOutcome::Performed(performed) =
        runtime
            .publication_port()
            .compare_and_publish(execution, candidate)
    else {
        panic!("the owned Birth performs")
    };
    let born = runtime.settle_performed_publication(performed).unwrap();
    release_test_commit_snapshot(&runtime, &born);
    (runtime, born.commit.commit_id, fresh().0)
}

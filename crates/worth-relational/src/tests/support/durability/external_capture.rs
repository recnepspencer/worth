//! External-member checkpoint capture and expansion for contract fixtures.
use super::*;
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::CanonicalCommitEnvelopeBodyOwnerPort as _;

pub(crate) fn capture_checkpoint_with_source(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
) -> Result<
    (
        crate::durability::data::RelationalNativeCheckpoint,
        Arc<dyn crate::durability::medium::RelationalDurableColdSource>,
    ),
    crate::durability::data::RelationalNativeCheckpointCaptureDenial,
> {
    let prior = runtime.durability.checkpoint_selection().snapshot();
    let mut current_members = Vec::new();
    let prior_source = if let Some(directory) = &prior {
        if let Ok(semantic) = directory.manifest.semantic_members(execution) {
            current_members.extend(semantic.iter().copied());
        }
        for root in directory.manifest.roots.iter() {
            for content in &root.content {
                current_members.push(content.member());
            }
        }
        Some(directory.source.clone())
    } else {
        None
    };
    let checkpoint = runtime
        .durability_authority()
        .native_checkpoint_with_policy(
            execution,
            policy,
            crate::durability::data::RelationalCheckpointArtifactPolicy::ExternalMembers {
                current_members: &current_members,
                source: prior_source.clone(),
            },
        )?;
    let source = captured_members_source_with_fallback(&checkpoint, prior_source);
    Ok((checkpoint, source))
}

impl OwnedTestDurableMedium {
    /// Build a recovery plan with the medium's filed external-member checkpoint
    /// expanded into in-memory `DurableCheckpoint` fields so contract tests can
    /// mutate specific fields and verify `runtime_rebuild` validation.
    pub(crate) fn expanded_recovery_plan(
        self: &Arc<Self>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        target: &RelationalRuntime,
        mode: crate::durability::data::RecoveryVerificationMode,
    ) -> Result<
        crate::durability::data::RecoveryPlan,
        crate::durability::data::RelationalRecoveryStop,
    > {
        let mut plan = self.recovery_plan(execution, target, mode)?;
        let filed = self.lock().checkpoint.clone();
        if let Some(filed) = filed {
            let expanded =
                crate::durability::log::native_checkpoint_codec::decode_expanded_checkpoint(
                    execution,
                    filed.checkpoint().bytes(),
                    self.clone(),
                )?
                .checkpoint;
            plan.checkpoint = Some(expanded);
        }
        Ok(plan)
    }
}

pub(crate) fn owned_output_runtime(
    medium: Option<&Arc<OwnedTestDurableMedium>>,
) -> (
    RelationalRuntime,
    crate::runtime::RelationalInitialSchemaInstallationReceipt,
) {
    let registry = runtime_with_test_schema().config().schema.registry.clone();
    let (schema, version) = registry.authoritative_schema_basis().unwrap().unwrap();
    let registry =
        crate::schema::current_publication_ownership::register_current_publication_storage(
            registry, &schema, version,
        )
        .unwrap();
    let builder = RelationalRuntimeApi::builder().schema_registry(registry);
    let mut runtime = match medium {
        Some(medium) => builder.build_durable(medium.attachment()),
        None => builder.build(),
    }
    .unwrap();
    let receipt = runtime
        .prepare_initial_schema_installation()
        .unwrap()
        .install(RelationalSchemaRegistry::new())
        .unwrap();
    (runtime, receipt)
}

pub(crate) struct OwnedOutputFixture {
    pub(crate) runtime: RelationalRuntime,
    pub(crate) installed: crate::mvcc::publication::application_publication::RelationalInstalledApplicationPublicationAuthority,
    pub(crate) born: CommitResult,
    pub(crate) source: crate::identity::data::EntityId,
    pub(crate) output: crate::identity::data::EntityId,
    pub(crate) owner: worth_proof::InstalledApplicationPublicationOwner,
}

impl OwnedOutputFixture {
    pub(crate) fn publish(
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        medium: Option<&Arc<OwnedTestDurableMedium>>,
    ) -> Self {
        Self::publish_with(execution, medium, |_| {})
    }

    /// Publish the same deterministic birth after `edit` changes its request.
    pub(crate) fn publish_with(
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        medium: Option<&Arc<OwnedTestDurableMedium>>,
        edit: impl FnOnce(
            &mut crate::mvcc::publication::application_publication::RequiredOutputPublication,
        ),
    ) -> Self {
        let (runtime, receipt) = owned_output_runtime(medium);
        let (owner, installed) = receipt.issue_application_publication_owner();
        let installed =
            installed.with_source_scope_owned_producers([("owned".to_owned(), KindId(1))]);
        let source = create_entity(execution, &runtime, "owned-source");
        let (born, output) = publish_owned_birth_with(
            execution,
            &runtime,
            &installed,
            &owner,
            source,
            "owned-output",
            edit,
        );
        Self {
            runtime,
            installed,
            owner,
            born,
            source,
            output,
        }
    }

    pub(crate) fn retire(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> CommitResult {
        retire_owned_output(
            execution,
            &self.runtime,
            &self.installed,
            &self.owner,
            &[self.source, self.output],
        )
    }
}

pub(crate) fn publish_owned_birth(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    installed: &crate::mvcc::publication::application_publication::RelationalInstalledApplicationPublicationAuthority,
    owner: &worth_proof::InstalledApplicationPublicationOwner,
    source: crate::identity::data::EntityId,
    key: &str,
) -> (CommitResult, crate::identity::data::EntityId) {
    publish_owned_birth_with(execution, runtime, installed, owner, source, key, |_| {})
}

fn publish_owned_birth_with(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    installed: &crate::mvcc::publication::application_publication::RelationalInstalledApplicationPublicationAuthority,
    owner: &worth_proof::InstalledApplicationPublicationOwner,
    source: crate::identity::data::EntityId,
    key: &str,
    edit: impl FnOnce(&mut crate::mvcc::publication::application_publication::RequiredOutputPublication),
) -> (CommitResult, crate::identity::data::EntityId) {
    let target = crate::transactions::data::CreatedEntityRef {
        partition_id: PartitionId::main(),
        kind_id: KindId(1),
        client_key: crate::symbols::data::ClientKey::raw(key),
    };
    let admission = owner.admit_required_output("owned", [1; 32]);
    let mut birth = crate::mvcc::publication::application_publication::native_birth_fixture(
        admission,
        vec![target.clone()],
    );
    if let crate::mvcc::publication::application_publication::RequiredOutputPublication::Birth {
        meaning,
        ..
    } = &mut birth
    {
        meaning.source_scope = source;
    }
    edit(&mut birth);
    let born = publish_owned_output(execution, runtime, installed, batch_create(key), birth);
    let output = born.created_entity(&target).unwrap();
    (born, output)
}

/// Recover a sealed birth from the medium after changing its recorded predecessor.
pub(crate) fn replay_resealed_owned_output_birth(
    tamper: impl FnOnce(&mut crate::history::data::CanonicalCommitEnvelopeBody),
) -> crate::durability::data::RelationalRecoveryStop {
    let host = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host);
    let medium = OwnedTestDurableMedium::new();
    let fixture = OwnedOutputFixture::publish(execution, Some(&medium));
    medium.rewrite_artifact_envelope(execution, fixture.born.patch_position(), tamper);
    readmitted_output(execution, &medium);
    let (result, commits) = recover_output(execution, &medium);
    assert_eq!(commits, 0);
    result.expect_err("replay must bind a birth to the independently recovered predecessor")
}

/// Publish an owned output, retire it, reseal its WAL frame after `tamper`, and
/// run normal WAL recovery into a fresh runtime.
pub(crate) fn replay_resealed_owned_output_retirement(
    tamper: impl FnOnce(&OwnedOutputFixture, &mut crate::history::data::CanonicalCommitEnvelopeBody),
    inspect_readmitted: impl FnOnce(
        &OwnedOutputFixture,
        &CommitResult,
        &crate::durability::migration::ReadmittedCanonicalCommit,
    ),
) -> (
    Result<
        crate::durability::data::RecoveryOutcome,
        crate::durability::data::RelationalRecoveryStop,
    >,
    usize,
) {
    let host = crate::test_execution_policy::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&host);
    let medium = OwnedTestDurableMedium::new();
    let fixture = OwnedOutputFixture::publish(execution, Some(&medium));
    let authored = create_entity_outcome(execution, &fixture.runtime, "later-authored-anchor");
    let co_anchor = changed_entities(&authored)[0];
    release_test_commit_snapshot(&fixture.runtime, &authored);
    let retirement = retire_owned_output(
        execution,
        &fixture.runtime,
        &fixture.installed,
        &fixture.owner,
        &[fixture.source, fixture.output, co_anchor],
    );
    let envelope = retirement.envelope();
    let recorded = envelope.authored_source_retirement().unwrap();
    assert_eq!(
        recorded.co_anchors,
        [(co_anchor, authored.commit.commit_id)]
    );
    assert_ne!(recorded.birth, authored.commit.commit_id);
    medium.rewrite_artifact_envelope(execution, retirement.patch_position(), |body| {
        tamper(&fixture, body);
    });
    let readmitted = readmitted_output(execution, &medium);
    inspect_readmitted(&fixture, &retirement, &readmitted);
    recover_output(execution, &medium)
}

pub(crate) fn readmitted_output(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    medium: &OwnedTestDurableMedium,
) -> crate::durability::migration::ReadmittedCanonicalCommit {
    let artifact = medium.latest_committed_artifact().unwrap();
    crate::facade::durability::RelationalCanonicalCommitArtifact::readmit(
        artifact.as_bytes(),
        execution,
    )
    .expect("the rewritten publication must pass frame and canonical readmission")
}

pub(crate) fn recover_output(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    medium: &Arc<OwnedTestDurableMedium>,
) -> (
    Result<
        crate::durability::data::RecoveryOutcome,
        crate::durability::data::RelationalRecoveryStop,
    >,
    usize,
) {
    let (mut recovered, _) = owned_output_runtime(None);
    let plan = medium
        .recovery_plan(
            execution,
            &recovered,
            crate::durability::data::RecoveryVerificationMode::NormalRecoveryVerification,
        )
        .expect("the WAL frame is structurally valid");
    let outcome = recovered.durability_recovery().recover(execution, plan);
    let commits = recovered.history().immutable_commit_count();
    (outcome, commits)
}

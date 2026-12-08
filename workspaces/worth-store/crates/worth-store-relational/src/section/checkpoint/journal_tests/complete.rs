//! Genuine Section Complete capture, actual selection and weak owner lifetime.
use super::*;
use crate::{RelationalSectionCheckpointDenial as Denial, RelationalSectionCloseDenial};
use worth_relational::facade::durability::RelationalCheckpointAcknowledgementDenial as Ack;
use worth_relational::facade::runtime::RelationalRuntimeCloseDenial;

fn serial_request() -> SerialRequest {
    SerialRequest::from_memory(
        SerialMemoryBudget::new(None),
        CancellationSource::new().token(),
        None,
    )
}

/// The one production preparation: the Home admission image is sealed from the
/// actual capture, then bound with the caller's World companion. This layer
/// owns no World, so the coordinates and companion are opaque fixture values.
fn stage_home_section(
    preparation: &crate::RelationalSectionCompleteCheckpointPreparation,
    serving: &ServingPhysicalRuntime,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<
    (
        crate::PreparedCompleteRelationalSection,
        crate::RelationalCheckpointStaging,
    ),
    Denial,
> {
    let records = serving.anchored_records().unwrap();
    let mut staging = crate::RelationalCheckpointStaging::begin(
        &records,
        AnchoredRecordName::new("home.checkpoint").unwrap(),
        0,
        crate::cold_source::test_store::placement(),
        PhysicalMutationDeadline::after_milliseconds(30_000).unwrap(),
    )
    .unwrap();
    let prepared = preparation
        .prepare_home(
            worth_foundational::facade::HomeIdentity::from_observed_bytes([7; 16]).unwrap(),
            [1, 0, 0],
            [9; 32],
            &mut staging,
            &records,
            execution,
        )
        .and_then(|captured| captured.bind_home_admission_section(b"world-companion", execution));
    match prepared {
        Ok(prepared) => Ok((prepared, staging)),
        Err(denial) => {
            staging.abort(&records).unwrap();
            Err(denial)
        }
    }
}

fn prepare_home_section(
    preparation: &crate::RelationalSectionCompleteCheckpointPreparation,
    serving: &ServingPhysicalRuntime,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<crate::PreparedCompleteRelationalSection, Denial> {
    let (prepared, staging) = stage_home_section(preparation, serving, execution)?;
    staging.abort(&serving.anchored_records().unwrap()).unwrap();
    Ok(prepared)
}

fn section(
    execution: &ExecutionRequest<'_, '_>,
) -> (
    tempfile::TempDir,
    crate::RelationalStoreSection,
    Arc<Selected>,
) {
    let directory = tempfile::tempdir().unwrap();
    let serving = Arc::new(test_store::initialize(directory.path()));
    let source = StoreColdSource::new(serving.clone());
    let selected = Arc::new(Selected::default());
    let schema = RelationalSchemaRegistry::new()
        .register_entity_kind(EntityKindRegistration {
            kind_id: KindId(1),
            kind_name: "complete.section".into(),
            schema_id: SchemaId("complete.section".into()),
            schema_version_id: SchemaVersionId(1),
            aspect_contract_declarations: KindAspectContractDeclarations::new(Vec::new()),
        })
        .unwrap();
    let producer = runtime(&serving, &source, &selected, &schema);
    let (_, basis) = producer
        .observe_branch(&producer.main_branch_identity())
        .unwrap();
    let mut transaction = producer
        .begin_branch_transaction(&basis, RelationalTransactionIntent::ordinary())
        .unwrap();
    transaction
        .push_batch(
            WorkerIntentBatch::new("complete-original").push(MutationIntent::Create(
                CreateIntent::Entity(EntitySpec {
                    partition_id: PartitionId::main(),
                    kind_id: KindId(1),
                    client_key: "complete-original".into(),
                    fields: Default::default(),
                }),
            )),
            execution.allocation_policy(),
        )
        .unwrap();
    let committed = transaction.commit(execution, &producer).unwrap();
    producer
        .snapshots()
        .release_snapshot(&committed.snapshot)
        .unwrap();
    drop(committed);
    drop(basis);
    let section = crate::RelationalStoreSection {
        source: None,
        runtime: Arc::new(producer),
        cold_source: source,
        serving,
        checkpoint_selection: selected.clone(),
    };
    (directory, section, selected)
}

#[test]
fn genuine_complete_section_retains_capture_and_resumes_same_selection_ack() {
    let serial = serial_request();
    let execution = &ExecutionRequest::serial(&serial);
    let (_directory, section, selected) = section(execution);
    let (prepared, mut staging) = stage_home_section(
        &section.complete_checkpoint_preparation(),
        &section.serving,
        execution,
    )
    .unwrap();
    assert_eq!(prepared.covered().0, 1);
    let native_magic = b"WORTH-REL-CHK32\n";
    let admission = prepared.admission_section().concat();
    assert_eq!(admission.len(), prepared.admission_section_len());
    assert!(admission
        .windows(native_magic.len())
        .any(|bytes| bytes == native_magic));
    prepared.validate_publication().unwrap();
    let unknown = execution
        .run_native_with_checkpoint(|context| prepared.acknowledge_selected(execution, context))
        .unwrap()
        .0
        .unwrap_err();
    assert!(matches!(
        unknown,
        Denial::Acknowledgement(Ack::SelectionNotKnown)
    ));
    *selected.subject.lock().unwrap() = prepared.publication_subject().cloned();
    let (members, member_memory) = prepared
        .prepare_staged_members(&[], &staging, execution)
        .unwrap();
    assert!(
        !members.is_empty(),
        "the actual original canonical frame is a selected member"
    );
    assert_eq!(staging.staged_chunks().len(), members.len());
    assert!(members
        .iter()
        .all(|member| matches!(member, AnchoredRecordMember::Staged { .. })));
    let published = staging
        .finalize(
            &section.serving.anchored_records().unwrap(),
            AnchoredRecordPublication::new(
                AnchoredRecordName::new("home.checkpoint").unwrap(),
                0,
                admission.clone(),
                crate::cold_source::test_store::placement(),
                PhysicalMutationDeadline::after_milliseconds(30_000).unwrap(),
            )
            .with_members(members),
        )
        .unwrap();
    *selected.receipt.lock().unwrap() = Some(match published {
        AnchoredRecordPublished::Published(receipt)
        | AnchoredRecordPublished::AlreadyPublished(receipt) => receipt,
    });
    execution
        .run_native_with_checkpoint(|context| prepared.acknowledge_selected(execution, context))
        .unwrap()
        .0
        .unwrap();
    execution
        .run_native_with_checkpoint(|context| prepared.acknowledge_selected(execution, context))
        .unwrap()
        .0
        .unwrap();
    assert_eq!(
        prepared.covered().0,
        1,
        "ACK retries keep the same captured result"
    );
    drop(member_memory);
    drop(prepared);
}

#[test]
fn cancelled_complete_capture_releases_the_staged_prefix_and_can_retry() {
    use worth_execution::ExecutionImmutableBytes;
    use worth_relational::facade::durability::{
        RelationalCheckpointMemberKind, RelationalCheckpointMemberPlacement,
        RelationalCheckpointMemberRefusal, RelationalCheckpointMemberSink,
        RelationalDurableMemberLocator, RelationalNativeCheckpointCaptureDenial,
    };

    struct CancelAfterMember<'a> {
        staging: &'a mut dyn RelationalCheckpointMemberSink,
        cancellation: &'a CancellationSource,
    }

    impl RelationalCheckpointMemberSink for CancelAfterMember<'_> {
        fn place(
            &mut self,
            kind: RelationalCheckpointMemberKind,
            locator: RelationalDurableMemberLocator,
            bytes: ExecutionImmutableBytes,
        ) -> Result<(), RelationalCheckpointMemberRefusal> {
            self.staging.place(kind, locator, bytes)?;
            self.staging.flush()?;
            self.cancellation.cancel();
            Ok(())
        }

        fn flush(&mut self) -> Result<(), RelationalCheckpointMemberRefusal> {
            self.staging.flush()
        }
    }

    let live = serial_request();
    let live = ExecutionRequest::serial(&live);
    let (_directory, section, _) = section(&live);
    let preparation = section.complete_checkpoint_preparation();
    let records = section.serving.anchored_records().unwrap();
    let mut staging = crate::RelationalCheckpointStaging::begin(
        &records,
        AnchoredRecordName::new("home.checkpoint").unwrap(),
        0,
        crate::cold_source::test_store::placement(),
        PhysicalMutationDeadline::after_milliseconds(30_000).unwrap(),
    )
    .unwrap();
    let cancellation = CancellationSource::new();
    let serial =
        SerialRequest::from_memory(SerialMemoryBudget::new(None), cancellation.token(), None);
    let result = preparation.capture_native(
        &ExecutionRequest::serial(&serial),
        RelationalCheckpointMemberPlacement::Streamed(&mut CancelAfterMember {
            staging: &mut staging.capture_sink(&records),
            cancellation: &cancellation,
        }),
    );
    let Err(Denial::Capture(RelationalNativeCheckpointCaptureDenial::Request(cause))) = result
    else {
        panic!("capture must stop on the invoking request after the first staged member");
    };
    assert!(matches!(
        cause,
        worth_relational::facade::transactions::RelationalExecutionDenialCause::Cancelled
    ));
    assert_eq!(staging.staged_chunks().len(), 1);
    assert!(matches!(
        staging.abort(&records).unwrap(),
        worth_store::physical_runtime::AnchoredRecordStagingReclamation::Released { .. }
    ));
    let retried = prepare_home_section(&preparation, &section.serving, &live).unwrap();
    assert_eq!(retried.covered().0, 1);
}

#[test]
fn weak_complete_preparation_preserves_close_stop_resume_and_owner_loss() {
    let serial = serial_request();
    let execution = &ExecutionRequest::serial(&serial);
    let (_directory, section, selected) = section(execution);
    let serving = section.serving.clone();
    let preparation = section.complete_checkpoint_preparation();
    let idle = preparation.clone();
    let stopped = CancellationSource::new();
    let stopped_serial =
        SerialRequest::from_memory(SerialMemoryBudget::new(None), stopped.token(), None);
    stopped.cancel();
    assert!(matches!(
        prepare_home_section(
            &preparation,
            &serving,
            &ExecutionRequest::serial(&stopped_serial)
        ),
        Err(Denial::Execution(
            worth_execution::WorkCeilingDenial::Stopped(_)
        ))
    ));
    let prepared = prepare_home_section(&preparation, &serving, execution).unwrap();
    let retirement = crate::PreparedRelationalSectionClose::prepare(execution).unwrap();
    let (section, retirement, cause) = match section.prepare_close(retirement, execution) {
        Err(refused) => refused,
        Ok(_) => panic!("the actual retained Complete capture must veto Native close"),
    };
    assert!(matches!(
        cause,
        RelationalSectionCloseDenial::Native(RelationalRuntimeCloseDenial::ReadCustodyRetained(_))
    ));
    drop(prepared);
    let closing = section
        .prepare_close(retirement, execution)
        .unwrap_or_else(|(_, _, cause)| {
            panic!("idle weak preparation cannot retain close custody: {cause:?}")
        });
    assert!(
        matches!(
            prepare_home_section(&preparation, &serving, execution),
            Err(Denial::Capture(_))
        ),
        "stopped Native owner cannot prepare through a weak port"
    );
    let (section, _retirement) = closing
        .resume()
        .unwrap_or_else(|_| panic!("reversible preparation retains the same serving owner"));
    let prepared = prepare_home_section(&idle, &serving, execution).unwrap();
    assert_eq!(prepared.covered().0, 1);
    drop(prepared);
    drop(selected);
    drop(section);
    assert!(matches!(
        prepare_home_section(&preparation, &serving, execution),
        Err(Denial::OwnerUnavailable)
    ));
}

#[test]
fn owned_visibility_cache_retires_before_external_capture_recheck_and_source_seal() {
    use worth_relational::facade::runtime::RelationalSourceCloseProgress as Progress;
    let serial = serial_request();
    let execution = &ExecutionRequest::serial(&serial);
    let (_directory, section, _selected) = section(execution);
    let serving = section.serving.clone();
    let native = section.runtime();
    let (_, basis) = native
        .observe_branch(&native.main_branch_identity())
        .unwrap();
    let snapshot = native
        .snapshots()
        .snapshot_for_observation(&basis.observation())
        .unwrap();
    drop(basis);
    drop(
        native
            .read_truth()
            .read_snapshot(&snapshot, execution)
            .unwrap()
            .unwrap(),
    );
    native.snapshots().release_snapshot(&snapshot).unwrap();
    drop(snapshot);
    let preparation = section.complete_checkpoint_preparation();
    let capture = prepare_home_section(&preparation, &serving, execution).unwrap();
    let retirement = crate::PreparedRelationalSectionClose::prepare(execution).unwrap();
    let mut closing = section
        .prepare_close(retirement, execution)
        .unwrap_or_else(|(_, _, cause)| panic!("the actual cache owns its read pins: {cause:?}"));
    let mut refused = false;
    for _ in 0..1000 {
        match closing.advance(execution, &serving) {
            Ok(Progress::Advanced) => {}
            Err(RelationalSectionCloseDenial::Native(
                RelationalRuntimeCloseDenial::ReadCustodyRetained(_),
            )) => {
                refused = true;
                break;
            }
            result => panic!("the original external capture must retain close: {result:?}"),
        }
    }
    assert!(
        refused,
        "the real capture still owns its original Native custody"
    );
    let mut closing = match closing.resume() {
        Err(closing) => closing,
        Ok(_) => panic!("retiring the actual cache forbids service restoration"),
    };
    assert!(matches!(
        prepare_home_section(&preparation, &serving, execution),
        Err(Denial::Capture(_))
    ));
    assert_eq!(capture.covered().0, 1);
    drop(capture);
    for _ in 0..1000 {
        match closing.advance(execution, &serving) {
            Ok(Progress::Advanced) => {}
            Ok(Progress::Complete) => return,
            result => panic!("same original owner must finish after capture release: {result:?}"),
        }
    }
    panic!("the finite original source graph must finish retirement");
}

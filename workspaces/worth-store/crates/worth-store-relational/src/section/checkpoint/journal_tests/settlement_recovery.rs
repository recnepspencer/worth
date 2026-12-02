//! Settlement output recovery through the physical Directory journal and checkpoint.
use super::*;
use worth_proof::InstalledApplicationPublicationOwner;
use worth_relational::facade::{
    history::CommitId,
    identity::EntityId,
    mvcc::{RelationalInstalledApplicationPublicationAuthority, RequiredOutputPublicationMeaning},
    runtime::RelationalInitialSchemaInstallationReceipt,
    schema::register_current_publication_storage,
};

mod directory;
mod settlement;
use directory::{initialize_store, reopen_store};
use settlement::{meaning, publish};

const PRODUCER: &str = "settlement.output";
const CRASH_DIRECTORY: &str = "WORTH_SETTLEMENT_WAL_CRASH_DIRECTORY";
const CRASHED_AFTER_SETTLEMENT: i32 = 86;

#[test]
fn directory_reopens_settlement_outputs_from_wal_and_checkpoint() {
    let request = SerialRequest::from_memory(
        SerialMemoryBudget::new(None),
        CancellationSource::new().token(),
        None,
    );
    let execution = &ExecutionRequest::serial(&request);
    let schema = schema();
    if let Some(directory) = std::env::var_os(CRASH_DIRECTORY) {
        crash_after_settlement(execution, std::path::Path::new(&directory), &schema);
    }

    let directory = tempfile::tempdir().unwrap();
    let (commit, scopes) = run_crashing_publisher(directory.path());
    let selected = Arc::new(Selected::default());
    let serving = reopen_store(directory.path());
    let source = StoreColdSource::new(serving.clone());
    let producer = recover(execution, &serving, &source, &selected, &schema, false);
    for (scope, anchor) in scopes {
        assert_output(
            execution,
            &producer.0,
            &producer.1,
            commit,
            anchor,
            &meaning(scope),
        );
    }
    checkpoint(execution, &serving, &source, &selected, &producer.0);
    drop(producer);
    drop(source);
    close(serving);

    let serving = reopen_store(directory.path());
    let source = StoreColdSource::new(serving.clone());
    let (reopened, installed) = recover(execution, &serving, &source, &selected, &schema, true);
    for (scope, anchor) in scopes {
        assert_output(
            execution,
            &reopened,
            &installed,
            commit,
            anchor,
            &meaning(scope),
        );
    }
}

fn crash_after_settlement(
    execution: &ExecutionRequest<'_, '_>,
    directory: &std::path::Path,
    schema: &RelationalSchemaRegistry,
) -> ! {
    let serving = Arc::new(initialize_store(directory));
    let source = StoreColdSource::new(serving.clone());
    let selected = Arc::new(Selected::default());
    let mut runtime = runtime(&serving, &source, &selected, schema);
    let (owner, installed) = issue(install(&mut runtime));
    let (commit, scopes) = publish(execution, &runtime, &owner, &installed);
    println!("settlement-coordinate {}", commit.0);
    for (scope, anchor) in scopes {
        println!(
            "settlement-scope {} {} {}",
            scope.local_slot_value(),
            scope.generation_value(),
            anchor.0
        );
    }
    use std::io::Write as _;
    std::io::stdout().flush().unwrap();
    // No close, checkpoint, or Rust destructor runs in the publishing process.
    std::process::exit(CRASHED_AFTER_SETTLEMENT);
}

fn run_crashing_publisher(directory: &std::path::Path) -> (CommitId, [(EntityId, CommitId); 3]) {
    let (_, module) = module_path!().split_once("::").unwrap();
    let court = format!("{module}::directory_reopens_settlement_outputs_from_wal_and_checkpoint");
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &court, "--nocapture"])
        .env(CRASH_DIRECTORY, directory)
        .output()
        .unwrap();
    assert_eq!(
        child.status.code(),
        Some(CRASHED_AFTER_SETTLEMENT),
        "{}\n{}",
        String::from_utf8_lossy(&child.stdout),
        String::from_utf8_lossy(&child.stderr),
    );
    let stdout = String::from_utf8(child.stdout).unwrap();
    let coordinate = stdout
        .lines()
        .find_map(|line| line.strip_prefix("settlement-coordinate "))
        .expect("publisher issued the settlement coordinate before exiting");
    let scopes: Vec<_> = stdout
        .lines()
        .filter_map(|line| line.strip_prefix("settlement-scope "))
        .map(|line| {
            let mut parts = line.split_whitespace();
            let slot = parts.next().unwrap().parse().unwrap();
            let generation = parts.next().unwrap().parse().unwrap();
            let anchor = CommitId(parts.next().unwrap().parse().unwrap());
            assert!(parts.next().is_none());
            (EntityId::new(PartitionId::main(), slot, generation), anchor)
        })
        .collect();
    (
        CommitId(coordinate.parse().unwrap()),
        scopes.try_into().unwrap(),
    )
}

fn schema() -> RelationalSchemaRegistry {
    use worth_foundational::facade::{aspects, AspectBinding, AspectIdentity, ScalarAspectType};
    use worth_relational::facade::schema::DeclaredAspectContractBinding;
    let field = worth_foundational::facade::FieldKey::new("name").unwrap();
    let name = DeclaredAspectContractBinding {
        binding: AspectBinding::EntityField { field },
        contract: aspects()
            .contract()
            .for_key(worth_foundational::facade::AspectKey::new("name").unwrap())
            .identified_by(AspectIdentity(1))
            .at_revision(aspects().vocabulary().revision(1))
            .scalar(ScalarAspectType::String),
    };
    let id = SchemaId("settlement-recovery".into());
    let version = SchemaVersionId(1);
    let registry = RelationalSchemaRegistry::new()
        .register_entity_kind(EntityKindRegistration {
            kind_id: KindId(1),
            kind_name: "settlement-record".into(),
            schema_id: id.clone(),
            schema_version_id: version,
            aspect_contract_declarations: KindAspectContractDeclarations::new(vec![name]),
        })
        .unwrap();
    register_current_publication_storage(registry, &id, version).unwrap()
}

fn install(runtime: &mut RelationalRuntime) -> RelationalInitialSchemaInstallationReceipt {
    runtime
        .prepare_initial_schema_installation()
        .unwrap()
        .install(RelationalSchemaRegistry::new())
        .unwrap()
}

fn issue(
    receipt: RelationalInitialSchemaInstallationReceipt,
) -> (
    InstalledApplicationPublicationOwner,
    RelationalInstalledApplicationPublicationAuthority,
) {
    let (owner, installed) = receipt.issue_application_publication_owner();
    (
        owner,
        installed.with_source_scope_owned_producers([(PRODUCER.to_owned(), KindId(1))]),
    )
}

fn close(serving: Arc<ServingPhysicalRuntime>) {
    let closed = Arc::try_unwrap(serving).ok().unwrap().close();
    assert_eq!(
        closed.records().posture(),
        worth_store::physical_runtime::RecordServingTerminalPosture::NoInspectionRequired
    );
}

fn checkpoint(
    execution: &ExecutionRequest<'_, '_>,
    serving: &ServingPhysicalRuntime,
    source: &Arc<StoreColdSource>,
    selected: &Arc<Selected>,
    runtime: &RelationalRuntime,
) {
    let prepared = crate::section::checkpoint::prepare(runtime, source, execution)
        .unwrap()
        .with_selection(selected.clone());
    *selected.subject.lock().unwrap() = prepared.publication_subject().cloned();
    prepared.validate_publication().unwrap();
    let (members, _member_memory) = prepared.prepare_members(&[], execution).unwrap();
    let published = serving
        .anchored_records()
        .unwrap()
        .publish(
            AnchoredRecordPublication::new(
                AnchoredRecordName::new("home.checkpoint").unwrap(),
                0,
                prepared.bytes().to_vec(),
                worth_store_testkit_store::fixture::placement(),
                PhysicalMutationDeadline::after_milliseconds(30_000).unwrap(),
            )
            .with_members(members),
        )
        .unwrap();
    *selected.receipt.lock().unwrap() = Some(match published {
        AnchoredRecordPublished::Published(value)
        | AnchoredRecordPublished::AlreadyPublished(value) => value,
    });
    execution
        .run_native_with_checkpoint(|context| prepared.acknowledge_selected(execution, context))
        .unwrap()
        .0
        .unwrap();
    *selected.receipt.lock().unwrap() = None;
    *selected.subject.lock().unwrap() = None;
}

fn recover(
    execution: &ExecutionRequest<'_, '_>,
    serving: &Arc<ServingPhysicalRuntime>,
    source: &Arc<StoreColdSource>,
    selected: &Arc<Selected>,
    schema: &RelationalSchemaRegistry,
    checkpointed: bool,
) -> (
    RelationalRuntime,
    RelationalInstalledApplicationPublicationAuthority,
) {
    let anchor = AnchoredRecordName::new("home.checkpoint").unwrap();
    let record = serving
        .anchored_records()
        .unwrap()
        .read(anchor, 1 << 30)
        .unwrap();
    let checkpoint = record.as_ref().map(|record| {
        let read = read_expected(source, record.version(), execution).unwrap();
        source
            .select_initial_members_from_read(&read, execution)
            .unwrap();
        crate::section::codec::decode(record.bytes(), execution).unwrap()
    });
    assert_eq!(checkpoint.is_some(), checkpointed);
    let covered = checkpoint.as_ref().map_or(0, |value| value.covered().0);
    let transitions = checkpoint
        .as_ref()
        .map_or(0, |value| value.covered_transitions().0);
    let recovery = RelationalDurableRecoverySource::new(
        checkpoint,
        crate::recovered_history::journal_tail(serving, covered).unwrap(),
        crate::recovered_transitions::transition_tail(serving, transitions).unwrap(),
        source.clone(),
    );
    let mut reopened = runtime(serving, source, selected, schema);
    let receipt = install(&mut reopened);
    let plan = reopened
        .durability()
        .recovery_plan_from_source(
            execution,
            recovery,
            RecoveryVerificationMode::NormalRecoveryVerification,
        )
        .expect("Directory evidence readmits");
    let outcome = reopened
        .durability_recovery()
        .recover(execution, plan)
        .expect("the original publication consumes the recorded allocations");
    assert_eq!(outcome.coverage.replayed_tail_commits == 0, checkpointed);
    let receipt = reopened
        .readmit_recovered_initial_schema_installation(receipt)
        .unwrap();
    (reopened, issue(receipt).1)
}

fn assert_output(
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    installed: &RelationalInstalledApplicationPublicationAuthority,
    commit: CommitId,
    anchor: CommitId,
    meaning: &RequiredOutputPublicationMeaning,
) {
    let (_, basis) = runtime
        .observe_branch(&runtime.main_branch_identity())
        .unwrap();
    assert_eq!(basis.observation().commit_id(), Some(commit));
    let current = runtime
        .readmit_current_owned_output_successor(execution, installed, &basis, PRODUCER, meaning)
        .unwrap()
        .expect("the originally settled output is current");
    assert_eq!(current.authority().publication_coordinate().0, anchor.0);
    assert_eq!(current.members().count(), 1);
}

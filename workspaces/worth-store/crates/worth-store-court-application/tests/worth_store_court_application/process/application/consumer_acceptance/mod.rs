//! Store Milestone 4 real-consumer acceptance (`plans/database-foundation/milestone-4.md`
//! §10): Daymark, Bank World, WORTH CAD and Semantic Git consumer patterns driven
//! through the real Relational, World, Store and application Home crates.
mod bank_world_server;
mod cad_brep_kernel;
mod daymark_desktop;
mod semantic_git_seam;

use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering};
use worth_execution::ExecutionRequest;
use worth_proof::TransitionOutcome;
use worth_relational::facade::config::{RelationalRuntimeProfile, ResidencyBudget};
use worth_relational::facade::history::BranchId;
use worth_relational::facade::identity::{EntityId, PartitionId};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::transactions::{
    CreateIntent, MutationIntent, RecordRef, WorkerIntentBatch,
};
use worth_store::physical_runtime::{
    AdmittedPhysicalRecordFormat, ManifestEntryCapacity, PhysicalMutationDeadline,
    PhysicalMutationIdempotencyMaterial, PhysicalMutationOutcome,
    PhysicalMutationPreparationSuccess, PhysicalMutationRequest, PhysicalReclaimBudget,
    PhysicalReclaimPassEnd, PhysicalRecordFormatDeclaration, PhysicalRecordPlacementPolicy,
    PhysicalRetirementDenial, ServingPhysicalRuntime,
};
use worth_store_testkit_application_oracle::facade::{home_opening, world_home};

pub(super) type WorldHome = world_home::WorldHomeFixture;

/// Open (or reopen) a Directory World Home whose Relational runtime enforces `budget`.
pub(super) fn open_budgeted(
    location: &Path,
    budget: ResidencyBudget,
    bootstrap: bool,
    execution: &ExecutionRequest<'_, '_>,
) -> WorldHome {
    let builder =
        crate::workload::runtime_builder(crate::schema_transition::SOURCE).residency_budget(budget);
    open_with(location, builder, bootstrap, execution)
}

/// Open a budgeted Directory World Home under a non-default Relational profile.
pub(super) fn open_profiled(
    location: &Path,
    budget: ResidencyBudget,
    profile: RelationalRuntimeProfile,
    bootstrap: bool,
    execution: &ExecutionRequest<'_, '_>,
) -> WorldHome {
    let builder = crate::workload::runtime_builder(crate::schema_transition::SOURCE)
        .profile(profile)
        .residency_budget(budget);
    open_with(location, builder, bootstrap, execution)
}

fn open_with(
    location: &Path,
    builder: worth_relational::facade::runtime::RelationalRuntimeBuilder,
    bootstrap: bool,
    execution: &ExecutionRequest<'_, '_>,
) -> WorldHome {
    let home = world_home::open(home_opening::request(location, builder), execution)
        .expect("open budgeted Directory World Home");
    if bootstrap {
        drop(home.bootstrap_root(execution));
    }
    home
}

/// One entity create in `partition` whose `name` field carries `payload_bytes` of data.
pub(super) fn create_record(
    step: usize,
    partition: u32,
    payload_bytes: usize,
) -> WorkerIntentBatch {
    let mut batch = crate::batches::create(step);
    let MutationIntent::Create(CreateIntent::Entity(spec)) = &mut batch.intents[0] else {
        panic!("entity create batch");
    };
    spec.partition_id = PartitionId(partition);
    if payload_bytes > 0 {
        let value = format!("rec-p{partition}-{step}-{}", "x".repeat(payload_bytes));
        spec.fields = crate::batches::field_patch("name", &value);
    }
    batch
}

/// The changed records of one committed batch, snapshot released.
pub(super) struct Committed {
    pub records: Vec<RecordRef>,
}

impl Committed {
    pub(super) fn entities(&self) -> Vec<EntityId> {
        self.records
            .iter()
            .filter_map(|record| match record {
                RecordRef::Entity(entity) => Some(*entity),
                RecordRef::Relation(_) => None,
            })
            .collect()
    }
}

pub(super) fn commit(
    runtime: &RelationalRuntime,
    execution: &ExecutionRequest<'_, '_>,
    branch: &BranchId,
    batch: WorkerIntentBatch,
) -> Committed {
    let done =
        crate::workload::commit(runtime, execution, branch, batch).expect("commit consumer batch");
    runtime
        .snapshots()
        .release_snapshot(&done.snapshot)
        .expect("release commit snapshot");
    Committed {
        records: done.changed_records.clone(),
    }
}

/// Fork `name` from the current head of `source`.
pub(super) fn fork(
    runtime: &RelationalRuntime,
    execution: &ExecutionRequest<'_, '_>,
    source: &BranchId,
    name: &BranchId,
) {
    let (_, fork_source) = runtime.observe_fork_source(source).expect("fork source");
    runtime
        .fork_branch(execution, name.clone(), fork_source)
        .expect("fork branch");
}

/// Archive then delete `name`, permanently retiring it.
pub(super) fn retire_branch(
    runtime: &RelationalRuntime,
    execution: &ExecutionRequest<'_, '_>,
    name: &BranchId,
) {
    let identity = runtime.branch_identity(name).expect("live branch");
    let lifecycle = runtime.owner_component_services();
    lifecycle
        .lifecycle_port()
        .archive_branch(execution, &identity)
        .expect("archive branch");
    lifecycle
        .lifecycle_port()
        .delete_branch(execution, &identity)
        .expect("delete branch");
    assert!(
        runtime.branch_identity(name).is_err(),
        "deleted branch name stays retired"
    );
}

/// Cold member reads Relational has faulted from Store since this Home opened.
pub(super) fn member_reads(home: &WorldHome) -> u64 {
    home.home.relational().cold_storage_reads().member_reads
}

/// Bytes and file count of the Home's physical record segments.
pub(super) fn segment_footprint(root: &Path) -> (u64, usize) {
    let Ok(entries) = std::fs::read_dir(root.join("families/records/segments")) else {
        return (0, 0);
    };
    entries
        .flatten()
        .filter_map(|entry| entry.metadata().ok().filter(|meta| meta.is_file()))
        .fold((0, 0), |(bytes, count), meta| {
            (bytes + meta.len(), count + 1)
        })
}

/// Store maintenance: rewrite the selected inline segment so its superseded
/// predecessor becomes displaced and reclaimable.
fn compact_selected_segment(serving: &ServingPhysicalRuntime) {
    static MATERIAL: AtomicU8 = AtomicU8::new(0);
    let key = serving
        .record_submission()
        .issue_idempotency_key(PhysicalMutationIdempotencyMaterial::new(
            [MATERIAL.fetch_add(1, Ordering::Relaxed); 32],
        ))
        .unwrap();
    let request = PhysicalMutationRequest::platform_durable(
        key,
        PhysicalMutationDeadline::after_milliseconds(30_000).unwrap(),
    );
    let format = AdmittedPhysicalRecordFormat::admit(
        PhysicalRecordFormatDeclaration::builder().admit().unwrap(),
    );
    let placement = PhysicalRecordPlacementPolicy::builder()
        .manifest_capacity(ManifestEntryCapacity::new(64).unwrap())
        .admit(format)
        .unwrap();
    let TransitionOutcome::Success(PhysicalMutationPreparationSuccess::Prepared(prepared)) =
        serving
            .record_submission()
            .rewrite_selected_inline_segment(placement, request)
            .into_raw()
    else {
        panic!("selected inline segment rewrite must prepare");
    };
    assert!(matches!(
        prepared.execute(),
        PhysicalMutationOutcome::Completed(_)
    ));
}

/// Store maintenance: compact the selected segment twice (the second rewrite
/// displaces bytes no older root can read), let a successor checkpoint move the
/// root past them, then reclaim. Returns `(retired bytes, segment bytes before
/// reclaim, segment bytes after reclaim)`. "Before" is measured after the
/// rewrites, so this proves displaced generations retire under live pins; it
/// does not prove retired branch records leave the Home (Store has no inline
/// record drop yet; see the Database Foundation roadmap's open gaps).
pub(super) fn compact_and_reclaim(
    home: &WorldHome,
    location: &Path,
    execution: &ExecutionRequest<'_, '_>,
) -> (u64, u64, u64) {
    for _ in 0..2 {
        crate::media_case::with_world_serving(home, compact_selected_segment);
        home.home
            .checkpoint(execution)
            .expect("successor checkpoint");
    }
    let (before, _) = segment_footprint(location);
    let retired = crate::media_case::with_world_serving(home, reclaim_displaced);
    let (after, _) = segment_footprint(location);
    (retired, before, after)
}

/// Bounded reclaim passes until nothing displaced remains or what remains is
/// protected by a live reader or pin. Returns retired bytes.
fn reclaim_displaced(serving: &ServingPhysicalRuntime) -> u64 {
    let mut retired_bytes = 0;
    for _ in 0..256 {
        let pass = serving.reclaim_within_budget(PhysicalReclaimBudget::new(4, u64::MAX));
        retired_bytes += pass.retired_bytes;
        match pass.end {
            PhysicalReclaimPassEnd::Drained
            | PhysicalReclaimPassEnd::Denied(PhysicalRetirementDenial::Protected) => {
                return retired_bytes
            }
            PhysicalReclaimPassEnd::BudgetExhausted => {}
            PhysicalReclaimPassEnd::Denied(denial) => panic!("reclaim refused: {denial:?}"),
        }
    }
    panic!("bounded reclaim passes must converge");
}

/// Retire `branches`, then run Store maintenance; returns what reclaim returned.
pub(super) fn retire_and_reclaim(
    home: &WorldHome,
    location: &Path,
    branches: &[BranchId],
    execution: &ExecutionRequest<'_, '_>,
) -> (u64, u64, u64) {
    let runtime = home.home.relational().runtime();
    for branch in branches {
        retire_branch(runtime, execution, branch);
    }
    home.home
        .checkpoint(execution)
        .expect("checkpoint after retirement");
    compact_and_reclaim(home, location, execution)
}

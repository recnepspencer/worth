//! Store Milestone 4 real-consumer acceptance (`plans/database-foundation/milestone-4.md`
//! §10): Daymark, Bank World, WORTH CAD and Semantic Git consumer patterns driven
//! through the real Relational, World, Store and application Home crates.
mod bank_world_server;
// Relational certification controls used by this court are debug-only.
#[cfg(debug_assertions)]
mod cad_brep_kernel;
mod commit_and_close_flush_cost;
mod daymark_desktop;
mod large_home_reopen;
mod retired_fork_scoped_index_reopen;
mod sealed_branch_space;
mod semantic_git_seam;
mod space_return;
mod wal_first_crash_recovery;

use std::path::Path;
use worth_execution::ExecutionRequest;
use worth_relational::facade::config::{RelationalRuntimeProfile, ResidencyBudget};
use worth_relational::facade::history::BranchId;
use worth_relational::facade::identity::{EntityId, PartitionId};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::transactions::{
    CreateIntent, MutationIntent, RecordRef, WorkerIntentBatch,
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
        let mut state = ((u64::from(partition) << 32) ^ (step as u64 + 1))
            .wrapping_mul(0x9e37_79b9_7f4a_7c15)
            | 1;
        let mut value = format!("rec-p{partition}-{step}-");
        let target = value.len() + payload_bytes;
        while value.len() < target {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            value.push(char::from(b'a' + (state % 26) as u8));
        }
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

/// Bytes of the files in one physical record family directory.
/// Queries live file handle metadata rather than `DirEntry::metadata` so
/// Windows NTFS does not report stale `0`-byte directory-entry sizes for a
/// freshly written segment whose cloned handle is still retained by
/// `FileMutationSequences`.
fn family_bytes(root: &Path, family: &str) -> u64 {
    let Ok(entries) = std::fs::read_dir(root.join("families/records").join(family)) else {
        return 0;
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            std::fs::File::open(&path)
                .and_then(|file| file.metadata())
                .or_else(|_| std::fs::metadata(&path))
                .ok()
                .filter(|meta| meta.is_file())
        })
        .map(|meta| meta.len())
        .sum()
}

/// The Home's physical record footprint: segment files plus arena files.
pub(super) fn footprint(root: &Path) -> Footprint {
    Footprint {
        segments: family_bytes(root, "segments"),
        arenas: family_bytes(root, "arenas"),
    }
}

/// Bytes of the record segment and arena families.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Footprint {
    pub segments: u64,
    pub arenas: u64,
}

impl Footprint {
    pub(super) const fn total(self) -> u64 {
        self.segments + self.arenas
    }
}

/// The footprint before and after one measured step.
#[derive(Debug, Clone, Copy)]
pub(super) struct SpaceReturn {
    pub before: Footprint,
    pub after: Footprint,
}

impl SpaceReturn {
    /// Segment and arena files together shrank.
    pub(super) fn assert_returned(self, what: &str) {
        assert!(
            self.after.total() < self.before.total(),
            "{what} returns record space to the Home directory: {self:?}"
        );
    }

    /// Segment files shrank. A court that retires an unsealed branch under
    /// long-lived pins measures from before the Home's first checkpoint
    /// value, which then stays live in the arena family.
    pub(super) fn assert_segments_returned(self, what: &str) {
        assert!(
            self.after.segments < self.before.segments,
            "{what} returns segment space to the Home directory: {self:?}"
        );
    }
}

/// An ordinary Home checkpoint: its scheduled maintenance repacks sparse
/// sealed pages, drains sparse arenas and reclaims whatever no live reader,
/// pin, lease or branch still reaches.
pub(super) fn checkpoint(home: &WorldHome, execution: &ExecutionRequest<'_, '_>) {
    home.home.checkpoint(execution).expect("Home checkpoint");
}

/// Ordinary checkpoints one retirement measurement runs. Each step of space
/// return waits for the read root the previous checkpoint selected to retire:
/// the first releases the retired branch's members, the second retires them
/// (repacking the pages and draining the arena they emptied), the third
/// retires the moved sources and vacated generations, and the drained arena
/// leaves once a later checkpoint covers its retirement.
const RETIREMENT_CHECKPOINTS: usize = 5;

/// Measure the footprint, retire `branches`, then run ordinary Home
/// checkpoints. "Before" is taken before retirement and before any maintenance.
pub(super) fn retire_and_checkpoint(
    home: &WorldHome,
    location: &Path,
    branches: &[BranchId],
    execution: &ExecutionRequest<'_, '_>,
) -> SpaceReturn {
    let before = footprint(location);
    let runtime = home.home.relational().runtime();
    for branch in branches {
        retire_branch(runtime, execution, branch);
    }
    for _ in 0..RETIREMENT_CHECKPOINTS {
        checkpoint(home, execution);
    }
    SpaceReturn {
        before,
        after: footprint(location),
    }
}

/// The effective value of `entity` at the head of `branch`.
pub(super) fn read_entity(
    runtime: &RelationalRuntime,
    execution: &ExecutionRequest<'_, '_>,
    branch: &BranchId,
    entity: EntityId,
) -> Option<String> {
    let (_, basis) = runtime
        .observe_branch(&runtime.branch_identity(branch).unwrap())
        .unwrap();
    let mut transaction = runtime
        .begin_branch_transaction(
            &basis,
            worth_relational::facade::mvcc::RelationalTransactionIntent::ordinary(),
        )
        .unwrap();
    transaction
        .read_entity(execution, entity)
        .unwrap()
        .effective()
        .map(|value| format!("{value:?}"))
}

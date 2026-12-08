//! Warm one-row commit stages measured through the public Native pipeline.
mod fixture;
mod scaling;

use crate::leased_preparation::ordinary_context::support::{
    aspect_key, field_key, string_field_patch,
};
use worth_execution::ExecutionRequest;
use worth_relational::facade::{
    identity::{EntityId, KindId, PartitionId},
    runtime::RelationalRuntime,
    symbols::ClientKey,
    transactions::{
        CreateIntent, EntityMutationIntent, EntitySpec, MutationIntent, UpdateEntityFieldsIntent,
        WorkerIntentBatch,
    },
};

/// One warm commit's per-stage allocation count, bytes and wall time.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct StageSample {
    pub(super) allocations: usize,
    pub(super) bytes: usize,
    pub(super) nanos: u128,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct CommitSample {
    pub(super) validate: StageSample,
    pub(super) prepare: StageSample,
    pub(super) publish: StageSample,
}

#[derive(Clone, Copy)]
pub(super) enum Sampling {
    MeasuredAllocations,
    LatencyOnly,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Edit {
    Update,
    Create,
}

pub(super) struct Populated {
    pub(super) runtime: RelationalRuntime,
    pub(super) rows: Vec<EntityId>,
}

pub(super) fn populate(
    execution: &ExecutionRequest<'_, '_>,
    rows: usize,
    untouched_kinds: u32,
    durable: bool,
) -> Populated {
    let runtime = fixture::runtime(untouched_kinds, durable);
    let rows = fixture::entities(execution, &runtime, rows);
    Populated { runtime, rows }
}

fn batch(edit: Edit, target: EntityId, ordinal: usize) -> WorkerIntentBatch {
    let value = format!("edit-{ordinal}");
    let intent = match edit {
        Edit::Update => MutationIntent::Entity(EntityMutationIntent::UpdateFields(
            UpdateEntityFieldsIntent {
                entity_id: target,
                fields: string_field_patch(aspect_key("name"), field_key("name"), &value).into(),
            },
        )),
        Edit::Create => MutationIntent::Create(CreateIntent::Entity(EntitySpec {
            partition_id: PartitionId::main(),
            kind_id: KindId(1),
            client_key: ClientKey::raw(format!("created-{ordinal}")),
            fields: string_field_patch(aspect_key("name"), field_key("name"), &value),
        })),
    };
    WorkerIntentBatch::new("warm-edit").push(intent)
}

/// Allocations are counted on this serial request thread only.
fn stage<T>(sampling: Sampling, work: impl FnOnce() -> T) -> (T, StageSample) {
    let started = std::time::Instant::now();
    match sampling {
        Sampling::MeasuredAllocations => {
            let (allocations, value) = super::allocation_attribution::measure_total(work);
            (
                value,
                StageSample {
                    allocations: allocations.count,
                    bytes: allocations.bytes,
                    nanos: started.elapsed().as_nanos(),
                },
            )
        }
        Sampling::LatencyOnly => {
            let value = tracking_allocator::AllocationRegistry::untracked(work);
            (
                value,
                StageSample {
                    nanos: started.elapsed().as_nanos(),
                    ..StageSample::default()
                },
            )
        }
    }
}

/// Commit one edit, measuring validation, preparation and publication.
pub(super) fn commit_one(
    execution: &ExecutionRequest<'_, '_>,
    populated: &Populated,
    edit: Edit,
    ordinal: usize,
    sampling: Sampling,
) -> CommitSample {
    let runtime = &populated.runtime;
    let target = populated.rows[ordinal % populated.rows.len()];
    let mut transaction = fixture::transaction(runtime);
    transaction
        .push_batch(batch(edit, target, ordinal), execution.allocation_policy())
        .unwrap();
    let (proposal, validate) = stage(sampling, || {
        runtime
            .validate_branch_transaction(execution, transaction)
            .unwrap()
    });
    let (candidate, prepare) = stage(sampling, || {
        runtime
            .prepare_validated_proposal(execution, proposal)
            .unwrap()
    });
    let (committed, publish) = stage(sampling, || fixture::publish(execution, runtime, candidate));
    fixture::release_test_commit_snapshot(runtime, &committed);
    CommitSample {
        validate,
        prepare,
        publish,
    }
}

/// Warm `populated`, then return `samples` measured commits of `edit`.
pub(super) fn measure(
    execution: &ExecutionRequest<'_, '_>,
    populated: &Populated,
    edit: Edit,
    warmup: usize,
    samples: usize,
    sampling: Sampling,
) -> Vec<CommitSample> {
    for ordinal in 0..warmup {
        commit_one(execution, populated, edit, ordinal, sampling);
    }
    (warmup..warmup + samples)
        .map(|ordinal| commit_one(execution, populated, edit, ordinal, sampling))
        .collect()
}

fn percentile(mut values: Vec<u128>, percent: usize) -> u128 {
    values.sort_unstable();
    values[(values.len() - 1) * percent / 100]
}

fn median_usize(mut values: Vec<usize>) -> usize {
    values.sort_unstable();
    values[values.len() / 2]
}

/// Median allocation count, median bytes, p50 and p95 microseconds.
fn summarize(
    samples: &[CommitSample],
    pick: impl Fn(&CommitSample) -> StageSample,
) -> (usize, usize, u128, u128) {
    let stages: Vec<_> = samples.iter().map(pick).collect();
    (
        median_usize(stages.iter().map(|s| s.allocations).collect()),
        median_usize(stages.iter().map(|s| s.bytes).collect()),
        percentile(stages.iter().map(|s| s.nanos).collect(), 50) / 1_000,
        percentile(stages.iter().map(|s| s.nanos).collect(), 95) / 1_000,
    )
}

pub(super) fn report(label: &str, samples: &[CommitSample], sampling: Sampling) {
    for (name, pick) in [
        (
            "validate",
            (|s: &CommitSample| s.validate) as fn(&CommitSample) -> StageSample,
        ),
        ("prepare", |s: &CommitSample| s.prepare),
        ("validate+prepare", |s: &CommitSample| StageSample {
            allocations: s.validate.allocations + s.prepare.allocations,
            bytes: s.validate.bytes + s.prepare.bytes,
            nanos: s.validate.nanos + s.prepare.nanos,
        }),
        ("publish", |s: &CommitSample| s.publish),
    ] {
        let (allocations, bytes, p50, p95) = summarize(samples, pick);
        match sampling {
            Sampling::MeasuredAllocations => eprintln!(
                "{label} {name}: allocs={allocations} bytes={bytes} p50={p50}us p95={p95}us"
            ),
            Sampling::LatencyOnly => eprintln!("{label} {name}: p50={p50}us p95={p95}us"),
        }
    }
}

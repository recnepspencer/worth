//! Capture the epoch kernel's observations for the executable Lean model.
use super::*;
use crate::domain_computation::primary_graph::invariant_projection::read_basis::footprint::ReadFootprintRecorder;
use serde_json::{json, Value};
use std::io::Write;
use worth_relational::facade::{
    identity::{EntityId, KindId, PartitionId},
    indexes::DerivedIndexId,
};

const ROOT: EntityId = EntityId::new(PartitionId::main(), 1, 1);
const OTHER: EntityId = EntityId::new(PartitionId::main(), 2, 1);
const INDEX: DerivedIndexId = DerivedIndexId(5);
const KIND: KindId = KindId(7);
const TOUCHED: &[RelationalDescriptiveTouch] = &[RelationalDescriptiveTouch::EntityLifecycle {
    entity: ROOT,
    kind: KIND,
}];
const UNRELATED: &[RelationalDescriptiveTouch] = &[RelationalDescriptiveTouch::EntityLifecycle {
    entity: OTHER,
    kind: KIND,
}];
const AGGREGATE: &[RelationalDescriptiveTouch] = &[RelationalDescriptiveTouch::AggregateTarget {
    index: INDEX,
    target: ROOT,
}];

#[test]
fn reading_touch_epochs_match_the_publication_model() {
    let complete = Some(&[][..]);
    let mut traces = Vec::new();
    traces.extend(trace_epochs(
        false,
        [
            (11, 2, 10, Some(UNRELATED), complete, true),
            (99, 1, 90, Some(TOUCHED), None, true),
            (12, 3, 11, Some(TOUCHED), complete, false),
            (13, 4, 12, Some(UNRELATED), complete, false),
        ],
    ));
    traces.extend(trace_epochs(
        false,
        [(11, 1, 9, Some(UNRELATED), complete, false)],
    ));
    traces.extend(trace_epochs(false, [(11, 1, 10, None, complete, false)]));
    traces.extend(trace_epochs(
        false,
        [(11, 1, 10, Some(UNRELATED), None, true)],
    ));
    traces.extend(trace_epochs(
        true,
        [(11, 1, 10, Some(UNRELATED), None, false)],
    ));
    traces.extend(trace_epochs(
        true,
        [
            (11, 1, 10, Some(UNRELATED), complete, true),
            (12, 2, 11, Some(UNRELATED), Some(AGGREGATE), false),
        ],
    ));
    if let Some(path) = std::env::var_os("WORTH_TOUCH_EPOCH_TRACE") {
        let mut file = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
        for trace in traces {
            writeln!(file, "{trace}").unwrap();
        }
        file.flush().unwrap();
    }
}

type ExpectedPublication = (
    u64,
    u64,
    u64,
    Option<&'static [RelationalDescriptiveTouch]>,
    Option<&'static [RelationalDescriptiveTouch]>,
    bool,
);

fn trace_epochs(
    requires_aggregate: bool,
    publications: impl IntoIterator<Item = ExpectedPublication>,
) -> Vec<Value> {
    let owner = Arc::new(ReadingTouchEpochs::default());
    let id = BranchId("epoch-court".into());
    let footprint = ReadFootprintRecorder::default();
    footprint.entity(ROOT);
    if requires_aggregate {
        footprint.incoming_aggregate(KIND, INDEX, ROOT);
    }
    let entry = owner
        .retain(id.clone(), Some(CommitId(10)), footprint.finish().unwrap())
        .unwrap();
    let state = |branch: &BranchEpoch| {
        let mut blocked = branch.uninterrupted;
        if requires_aggregate {
            blocked = blocked.max(branch.complete_aggregates);
        }
        for address in entry.footprint.addresses() {
            blocked = blocked.max(branch.postings[address].touched);
        }
        [branch.head.unwrap().0, branch.position, blocked]
    };
    publications
        .into_iter()
        .map(
            |(commit, position, parent, touches, aggregate_touches, expected_hit)| {
                let (before, after) = {
                    let mut branches = owner.branches();
                    let branch = branches.get_mut(&id).unwrap();
                    let before = state(branch);
                    branch.observe(EpochPublication {
                        commit: CommitId(commit),
                        position,
                        first_parent: Some(CommitId(parent)),
                        touches,
                        aggregate_touches,
                    });
                    (before, state(branch))
                };
                let hit = entry.holds_at(Some(CommitId(after[0])));
                assert_eq!(hit, expected_hit, "publication {commit} at {position}");
                json!({
                    "kind": "touch_epoch",
                    "before": before,
                    "commit": commit,
                    "position": position,
                    "parent": parent,
                    "touches": touch_labels(touches),
                    "aggregates": touch_labels(aggregate_touches),
                    "requires_aggregate": requires_aggregate,
                    "observed": entry.observed,
                    "touch": ROOT.local_slot.0,
                    "after": after,
                    "hit": hit,
                })
            },
        )
        .collect()
}

fn touch_labels(touches: Option<&[RelationalDescriptiveTouch]>) -> Option<Vec<u64>> {
    touches.map(|touches| {
        touches
            .iter()
            .map(|touch| match touch {
                RelationalDescriptiveTouch::EntityLifecycle { entity, .. } => entity.local_slot.0,
                RelationalDescriptiveTouch::AggregateTarget { target, .. } => target.local_slot.0,
                _ => unreachable!("the court emits lifecycle and aggregate touches"),
            })
            .collect()
    })
}

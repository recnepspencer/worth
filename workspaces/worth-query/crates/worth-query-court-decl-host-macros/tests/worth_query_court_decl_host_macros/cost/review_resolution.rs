//! One conflict resolution and Native validation beside disconnected graph rows.
use std::time::Instant;

use worth_query_host::facade::branches::{LifecycleResolution, MergeConflict, RelationResolution};

use crate::branch_merge_dx::reviewing::{conflicted, head, propose};
use crate::branch_merge_dx::{schema::Edit, Stockroom};
use crate::cost::measure;
use worth_query_host::facade::product::WorthQueryProductBranch as Branch;

#[derive(Clone, Copy, Debug)]
enum Conflict {
    Relation,
    Lifecycle,
}

impl Conflict {
    fn branches(self, room: &Stockroom) -> (Branch, Branch) {
        match self {
            Self::Relation => {
                let target = room.cut(room.main(), "relation-target");
                room.edit(target, "bolt", Edit::DependOn("nut".into(), 10));
                let source = room.cut(target, "relation-source");
                room.edit(target, "bolt", Edit::ChangeDependency("nut".into(), 20));
                room.edit(source, "bolt", Edit::RemoveDependency("nut".into()));
                room.edit(source, "nut", Edit::DependOn("bolt".into(), 30));
                (target, source)
            }
            Self::Lifecycle => {
                let target = room.cut(room.main(), "lifecycle-target");
                let source = room.cut(target, "lifecycle-source");
                room.edit(source, "nut", Edit::Retitle("wing nut".into()));
                room.edit(target, "nut", Edit::Discard);
                (target, source)
            }
        }
    }

    fn sample(self, room: &Stockroom, (target, source): (Branch, Branch), sample: usize) -> Sample {
        let original_head = head(room, target);
        let agent = room.session();
        let request = format!("measure {self:?} review {sample}");
        let mut draft = conflicted(propose(room, target, source, &request));
        let conflict = draft.next_unresolved(&agent).unwrap().unwrap();
        let mut ns = 0;
        let mut sealed = None;
        let (calls, bytes) = measure(|| {
            let start = Instant::now();
            match (self, conflict) {
                (Self::Relation, MergeConflict::Relation(conflict)) => {
                    draft.resolve_relation(&agent, conflict, RelationResolution::KeepSource)
                }
                (Self::Lifecycle, MergeConflict::Lifecycle(conflict)) => draft.resolve_lifecycle(
                    &agent,
                    conflict,
                    LifecycleResolution::KeepModifiedAndRestore,
                ),
                (_, other) => panic!(
                    "expected {self:?}, found {}",
                    other.conflict().kind().code()
                ),
            }
            .unwrap();
            sealed = Some(draft.seal(&agent).map_err(|(_, denial)| denial).unwrap());
            ns = start.elapsed().as_nanos();
        });
        let sealed = sealed.expect("the review sealed");
        if sample == 0 {
            let packet = agent.branches().review_packet(sealed.id()).unwrap();
            assert_eq!(packet.resolved_conflicts().len(), 1);
            assert!(
                !packet.changes().is_empty(),
                "the choice stages a graph change"
            );
        }
        sealed.cancel(&agent).map_err(|(_, denial)| denial).unwrap();
        assert_eq!(head(room, target), original_head);
        Sample { calls, bytes, ns }
    }
}

#[derive(Clone, Copy)]
struct Sample {
    calls: usize,
    bytes: usize,
    ns: u128,
}

fn compare(conflict: Conflict, [small, large]: [&Stockroom; 2]) {
    let [small_branches, large_branches] = [small, large].map(|room| conflict.branches(room));
    let mut timings = [Vec::new(), Vec::new()];
    let mut totals = [(0, 0), (0, 0)];
    for index in 0..65 {
        let small = || conflict.sample(small, small_branches, index);
        let large = || conflict.sample(large, large_branches, index);
        let [small, large] = if index % 2 == 0 {
            [small(), large()]
        } else {
            let large = large();
            [small(), large]
        };
        if index == 0 {
            continue;
        }
        assert!(
            small.calls > 0 && large.calls > 0 && large.calls * 10 <= small.calls * 11,
            "{conflict:?} allocation calls, sample {index}: {} → {}",
            small.calls,
            large.calls,
        );
        for ((calls, bytes), sample) in totals.iter_mut().zip([small, large]) {
            *calls += sample.calls;
            *bytes += sample.bytes;
        }
        timings[0].push(small.ns);
        timings[1].push(large.ns);
    }
    let [(calls, bytes), (more_calls, more_bytes)] = totals;
    println!(
        "{conflict:?}: {calls} → {more_calls} allocation calls ({:.6}x), \
         {bytes} → {more_bytes} bytes ({:.6}x) over {} samples per size",
        more_calls as f64 / calls as f64,
        more_bytes as f64 / bytes as f64,
        timings[0].len(),
    );
    // All measured pairs contribute. Equal workloads can cross a page or
    // journal allocation boundary on different trials.
    assert!(
        bytes > 0 && more_bytes > 0 && more_bytes * 10 <= bytes * 11,
        "{conflict:?} allocated bytes over all paired trials: {bytes} → {more_bytes}"
    );
    let [base, grown] = timings.map(|mut samples| {
        samples.sort_unstable();
        samples[samples.len() / 2]
    });
    println!(
        "{conflict:?}: median {base} → {grown} ns ({:.6}x)",
        grown as f64 / base as f64
    );
    assert!(base > 0 && grown > 0 && grown * 10 <= base * 11);
}

#[test]
fn resolving_and_sealing_one_conflict_is_flat_in_untouched_rows() {
    let [small, large] = [1_000, 10_000].map(|rows| Stockroom::open(None, rows - 2));
    // Time both cases on one worker, with the same pair of installed Homes.
    // Their branch histories diverge independently from the untouched graph.
    compare(Conflict::Relation, [&small, &large]);
    compare(Conflict::Lifecycle, [&small, &large]);
}

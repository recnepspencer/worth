//! The real group state's kept-delta transitions as a conformance trace for
//! the proved Lean model (`proofs/lean/canonical_group_delta`).
//!
//! One group is created, attached to, detached from (one and two members),
//! re-carried, re-roled, retired and revived, then attached to again. Every
//! step's transition is encoded and decoded through the WPGL v3 frame and
//! applied by `BranchGroupState::apply` (verification and installation); a
//! second state replays every decoded frame from empty, as `GROUP_LOG`
//! replay does. Each step records the group's prior membership, the
//! recorded delta, the installed and replayed memberships and the delta's
//! wire bytes. With `WORTH_GROUP_DELTA_TRACE=<path>` the steps are written as
//! NDJSON, which `lake exe conformance <path>` checks against the proved
//! `applyDelta`, `diff` and `encode`.
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::sync::Arc;

use crate::contracts::aggregate_identity::group_lineage::AggregateGroupLineageEvent as Event;
use crate::contracts::aggregate_identity::transition::group::delta::{
    AggregateGroupAssignment, AggregateGroupChange, AggregateGroupMemberDelta,
};
use crate::contracts::aggregate_identity::transition::group::model::{
    AggregateGroupMember, AggregateGroupMembers, AggregateMemberRole as Role,
    CanonicalGroupMemberIdentity as Name,
};
use crate::contracts::aggregate_identity::transition::group::state_view::AggregateGroupStateView;
use crate::contracts::graph_member::key::{NativeMemberKey, ProjectedMemberCoordinate};
use crate::contracts::history::data::coordinates::CommitId;
use crate::contracts::projected_member_domain::ProjectedMemberDomainIdentity;
use crate::contracts::schema::data::{SchemaId, SchemaVersionId};
use crate::durability::naming::{decode_group_lineage_frame, encode_group_lineage_frame};
use crate::lineage::naming_pages::tables::GROUP_LIVE;
use crate::lineage::tiered::{HiddenCommits, NamingReadScope};

use super::group_table::GroupTable;

use super::kept_delta_installation::{carrier, committed, group, name};
use super::{BranchGroupState, CommittedGroupTransition};

const GROUP: u8 = 10;

/// One step of the trace.
enum Step {
    Born(Vec<(u8, u32, Role)>),
    Kept(Vec<u8>, Vec<(u8, u32, Role)>),
    Retired,
    Revived(Vec<(u8, u32, Role)>),
}

fn member_coordinate(n: u8, generation: u32) -> (Name, NativeMemberKey) {
    let Some(case) = (match n {
        200 => Some("Negative"),
        201 => Some("Positive"),
        _ => None,
    }) else {
        return (name(n), carrier(n, generation));
    };
    let native = NativeMemberKey::Projected(
        std::sync::Arc::new(ProjectedMemberCoordinate {
            domain: ProjectedMemberDomainIdentity {
                schema: SchemaId("test".into()),
                version: SchemaVersionId(1),
                name: "FaceSide".into(),
            },
            carrier: carrier(200, generation).carrier(),
            case: case.into(),
        })
        .into(),
    );
    (Name::for_member(name(200).carrier_name(), &native), native)
}

fn members(entries: &[(u8, u32, Role)]) -> AggregateGroupMembers {
    let mut set = AggregateGroupMembers::new();
    for &(n, generation, role) in entries {
        let (name, carrier) = member_coordinate(n, generation);
        set.insert(name, carrier, role).unwrap();
    }
    set
}

fn transition(step: &Step) -> CommittedGroupTransition {
    let assign = |change| AggregateGroupAssignment {
        identity: group(GROUP),
        anchor: name(1),
        sources: Vec::new(),
        change,
    };
    match step {
        Step::Born(entries) => committed(
            vec![assign(AggregateGroupChange::Born(members(entries)))],
            BTreeSet::from([Event::Born {
                group: group(GROUP),
            }]),
        ),
        Step::Revived(entries) => committed(
            vec![assign(AggregateGroupChange::Revived(members(entries)))],
            BTreeSet::from([Event::Revived {
                group: group(GROUP),
            }]),
        ),
        Step::Kept(removed, upserted) => {
            let mut delta = AggregateGroupMemberDelta::new();
            for n in removed {
                delta.remove(member_coordinate(*n, 1).0).unwrap();
            }
            for &(n, generation, role) in upserted {
                let (name, carrier) = member_coordinate(n, generation);
                delta.upsert(name, carrier, role).unwrap();
            }
            committed(
                vec![assign(AggregateGroupChange::Kept(delta))],
                BTreeSet::new(),
            )
        }
        Step::Retired => {
            let mut retired = committed(
                Vec::new(),
                BTreeSet::from([Event::Retired {
                    group: group(GROUP),
                }]),
            );
            retired.transition.retired.insert(group(GROUP));
            retired
        }
    }
}

/// The step's frame with its membership change emptied: the difference in
/// bytes is the change's own wire size.
fn emptied(step: &Step) -> CommittedGroupTransition {
    match step {
        Step::Born(_) => transition(&Step::Born(Vec::new())),
        Step::Revived(_) => transition(&Step::Revived(Vec::new())),
        Step::Kept(..) => transition(&Step::Kept(Vec::new(), Vec::new())),
        Step::Retired => transition(&Step::Retired),
    }
}

fn group_members(state: &BranchGroupState) -> AggregateGroupMembers {
    let scope = NamingReadScope::new();
    let read = state.read(&scope);
    let members = read
        .scheme("t.loop")
        .map(|groups| AggregateGroupStateView::members(&groups, &group(GROUP)))
        .unwrap_or_default();
    assert!(scope.failure().is_none());
    members
}

fn json_members<'m>(entries: impl Iterator<Item = (&'m Name, &'m AggregateGroupMember)>) -> String {
    let mut out = String::from("[");
    for (at, (n, member)) in entries.enumerate() {
        let entity = member.carrier.carrier();
        let number = match n {
            Name::Entity(name) => name.as_bytes()[0],
            Name::ProjectedCase { case, .. } if case == "Negative" => 200,
            Name::ProjectedCase { case, .. } if case == "Positive" => 201,
            _ => panic!("unexpected case in trace"),
        };
        let carried = entity.local_slot_value() * 1_000 + u64::from(entity.generation_value());
        let role = member.role as u8;
        let sep = if at == 0 { "" } else { "," };
        let _ = write!(out, "{sep}[{number},{carried},{role}]");
    }
    out.push(']');
    out
}

fn steps() -> Vec<Step> {
    use Role::{Anchor, Boundary, Interior};
    let o = |n| (n, 1, Interior);
    vec![
        Step::Born(vec![(1, 1, Anchor), o(2), o(3), o(4), o(5)]),
        Step::Kept(Vec::new(), vec![o(6), o(200), o(201)]),
        Step::Kept(vec![3, 200], Vec::new()),
        Step::Kept(Vec::new(), vec![(2, 2, Interior)]),
        Step::Kept(Vec::new(), vec![(4, 1, Boundary)]),
        Step::Kept(vec![5, 6], vec![o(7)]),
        Step::Retired,
        Step::Revived(vec![(1, 1, Anchor), (2, 2, Interior), o(8)]),
        Step::Kept(vec![8], vec![o(9), (2, 3, Boundary)]),
    ]
}

#[test]
fn kept_delta_transitions_replay_and_trace_against_the_proved_model() {
    replaced_row_trace();
    replaced_rows_match_copied_snapshots();
    let mut warm = BranchGroupState::default();
    let mut frames = Vec::new();
    let mut trace = String::new();
    for (at, step) in steps().iter().enumerate() {
        let commit = CommitId(at as u64 + 1);
        let prior = group_members(&warm);
        let committed = transition(step);
        let frame = encode_group_lineage_frame(std::slice::from_ref(&committed)).unwrap();
        let decoded = decode_group_lineage_frame(&frame).unwrap();
        assert_eq!(decoded, vec![committed.clone()], "WPGL v3 round-trips");
        warm.apply(commit, &decoded).unwrap();
        frames.push((commit, frame.clone()));
        let mut replayed = BranchGroupState::default();
        for (at, bytes) in &frames {
            replayed
                .apply(*at, &decode_group_lineage_frame(bytes).unwrap())
                .unwrap();
        }
        let (post, again) = (group_members(&warm), group_members(&replayed));
        assert_eq!(post, again, "GROUP_LOG replay reaches the warm state");
        // A fork behind the head holds what replay through its cutoff holds,
        // before and after it commits on its own.
        for cutoff in 0..=at as u64 {
            let mut fork = warm.fork_at(CommitId(cutoff), None);
            let mut replayed = BranchGroupState::default();
            for (at, bytes) in &frames {
                let frame = decode_group_lineage_frame(bytes).unwrap();
                if at.0 > cutoff {
                    fork.apply(CommitId(at.0 + 100), &frame).unwrap();
                }
                replayed.apply(*at, &frame).unwrap();
                let same = group_members(&fork) == group_members(&replayed);
                assert!(at.0 < cutoff || same, "{cutoff} {at:?}");
            }
        }
        let base = encode_group_lineage_frame(&[emptied(step)]).unwrap().len();
        let (kind, removed, upserted) = match step {
            Step::Born(entries) => ("born", Vec::new(), members(entries)),
            Step::Revived(entries) => ("revived", Vec::new(), members(entries)),
            Step::Kept(removed, entries) => ("kept", removed.clone(), members(entries)),
            Step::Retired => ("retired", Vec::new(), AggregateGroupMembers::new()),
        };
        let _ = writeln!(
            trace,
            r#"{{"step":{at},"kind":"{kind}","prior":{},"removed":{removed:?},"upserted":{},"post":{},"replayed":{},"wire_delta_bytes":{}}}"#,
            json_members(prior.iter()),
            json_members(upserted.iter()),
            json_members(post.iter()),
            json_members(again.iter()),
            frame.len() - base,
        );
    }
    if let Ok(path) = std::env::var("WORTH_GROUP_DELTA_TRACE") {
        std::fs::write(path, trace).unwrap();
    }
}

fn replaced_row_trace() {
    let mut table = GroupTable::over(GROUP_LIVE, None);
    let key = ("trace".into(), 0u64);
    let mut hidden = HiddenCommits::default();
    let mut ops = Vec::new();
    let work = std::cell::Cell::new(0);
    let admit = |units, _| {
        work.set(work.get() + units);
        Ok(())
    };
    let read = |table: &GroupTable<u64, u64>| {
        work.set(0);
        let value = table
            .get_funded(&key, &NamingReadScope::admitted(&admit))
            .unwrap();
        (value.map(|v| v.value), work.get())
    };
    let json = |value: Option<u64>| value.map_or("null".into(), |v| v.to_string());
    let depth = (0..200).flat_map(|step| {
        let c = 10 + 2 * step;
        [(c, 0, 80), (c + 1, 0, 90), (c, c + 1, 80)]
    });
    // Two independent births, then a fork before the second branch's update.
    let nested = [
        (3, 0, 30),
        (4, 0, 40),
        (2, 4, 0),
        (5, 0, 50),
        (6, 0, 60),
        (5, 6, 50),
        (7, 0, 70),
        (8, 0, 0),
    ];
    for (at, through, value) in nested.into_iter().chain(depth) {
        let expected = (value != 0).then_some(value);
        if through == 0 {
            let prior = table.get(&key).unwrap();
            table.set(CommitId(at), key.clone(), prior, expected);
            ops.push(format!(r#"["write",{at},{}]"#, json(expected)));
        } else {
            hidden.hide(CommitId(at), CommitId(through));
            table.hide_commits(Arc::new(hidden.clone()), None);
            ops.push(format!(r#"["fork",{at},{through}]"#));
            let mut settled = table.fork(None);
            settled.settle("trace", None, true).unwrap();
            let (value, _) = read(&settled);
            assert_eq!(value, expected);
            ops.push(format!(r#"["settled_read",{}]"#, json(value)));
        }
        let (value, cost) = read(&table);
        assert_eq!(value, expected, "nested fork row after {at}/{through}");
        assert!(
            cost <= 3,
            "row read charged {cost} seeks after {at}/{through}"
        );
        ops.push(format!(r#"["read",{}]"#, json(value)));
    }
    if let Ok(dir) = std::env::var("WORTH_PERSISTENT_NAMING_TRACE_DIR") {
        let path = std::path::Path::new(&dir).join("replaced_rows.ndjson");
        let trace = format!(r#"{{"kind":"replaced_rows","ops":[{}]}}"#, ops.join(","));
        std::fs::write(path, trace).unwrap();
    }
}

fn replaced_rows_match_copied_snapshots() {
    let key = ("trace".into(), 0u64);
    let mut random = 1u64;
    let mut pick = |n: usize| {
        random = random.wrapping_mul(6364136223846793005).wrapping_add(1);
        (random >> 32) as usize % n
    };
    for trial in 0..1000 {
        let empty = GroupTable::over(GROUP_LIVE, None);
        let mut branches = vec![(empty, HiddenCommits::default(), vec![(0, None)])];
        for at in 1..=200 {
            let branch = pick(branches.len());
            let (table, hidden, history) = &mut branches[branch];
            let (head, prior) = *history.last().unwrap();
            let observed = match pick(10) {
                0 | 1 => {
                    let cut = pick(history.len());
                    let (mut fork, mut hidden) = (table.fork(None), hidden.clone());
                    if history[cut].0 < head {
                        hidden.hide(CommitId(history[cut].0), CommitId(head));
                        fork.hide_commits(Arc::new(hidden.clone()), None);
                    }
                    let copied = history[..=cut].to_vec();
                    branches.push((fork, hidden, copied));
                    branches.len() - 1
                }
                action => {
                    if action == 2 {
                        table.settle("trace", None, true).unwrap();
                        *hidden = HiddenCommits::default();
                    } else if action > 4 || prior.is_some() {
                        let value = (action > 4).then_some(at);
                        table.set(CommitId(at), key.clone(), table.get(&key).unwrap(), value);
                        history.push((at, value));
                    }
                    branch
                }
            };
            let (table, _, history) = &branches[observed];
            assert_eq!(
                table.get(&key).unwrap().map(|v| v.value),
                history.last().unwrap().1,
                "trial {trial}, operation {at}"
            );
        }
    }
}

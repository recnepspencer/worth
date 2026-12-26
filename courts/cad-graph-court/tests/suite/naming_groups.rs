//! Group names over a parts graph: a group is named by authored inputs
//! alone; when its members regroup, its scheme's continuity rule decides
//! which successor keeps the identity — the one holding its anchor, the
//! one sharing most of its boundary, or the one its producer tags with the
//! same role — and a dissolved group revives on the same lineage row. A
//! spin-off carries the role its producer tagged it with, and a group's
//! successors are found by the carriers their members stand on.

use cad_graph_court::READER;
use worth_id::EntityId;
use worth_relational::{
    Birth, EntityName, GroupName, GroupPart, NameSelection, NameSpec, ResolvedName, MAIN,
};

use super::part_graph::{blank, Parts, ANCHORED, BOUNDED, PARTS, ROLED};

/// `count` committed parts, each named.
fn members(parts: &Parts, count: usize) -> (Vec<EntityId>, Vec<EntityName>) {
    let holders = parts.parts(count);
    let names = parts.act(|tx| {
        holders
            .iter()
            .enumerate()
            .map(|(at, holder)| {
                let spec = NameSpec::new(PARTS, format!("member-{at}").as_bytes());
                Ok(tx.name_entity(*holder, &spec)?.0)
            })
            .collect()
    });
    (holders, names)
}

fn group(parts: &Parts, scheme: u32, role: u32, members: &[EntityName]) -> GroupName {
    let spec = NameSpec::new(scheme, b"pattern").role(role);
    parts.act(|tx| Ok(tx.name_group(&spec, members)?.0))
}

fn regroup(parts: &Parts, group: GroupName, split: &[(u32, Vec<EntityName>)]) -> Vec<GroupName> {
    let split: Vec<GroupPart> = split
        .iter()
        .map(|(role, members)| GroupPart {
            role: *role,
            members: members.clone(),
        })
        .collect();
    parts.act(|tx| tx.regroup(&[group], &split))
}

fn pick(names: &[EntityName], at: &[usize]) -> Vec<EntityName> {
    at.iter().map(|at| names[*at]).collect()
}

/// The member positions in name order: position 0 is the anchor.
fn by_name(names: &[EntityName]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..names.len()).collect();
    order.sort_by_key(|at| names[*at]);
    order
}

#[test]
fn an_anchored_group_continues_on_the_side_holding_its_anchor() {
    let parts = Parts::new(blank());
    let (_, names) = members(&parts, 4);
    let order = by_name(&names);
    let g = group(&parts, ANCHORED, 0, &names);
    let anchor_side = pick(&names, &[order[0], order[3]]);
    let other_side = pick(&names, &[order[1], order[2]]);
    let next = regroup(&parts, g, &[(0, other_side), (0, anchor_side)]);
    assert_eq!(next[1], g);
    assert_ne!(next[0], g);
    let lineage = parts.act(|tx| tx.lineage(next[0]));
    assert_eq!(lineage.parents(), vec![g]);
}

#[test]
fn an_anchored_group_whose_anchor_leaves_moves_its_anchor_and_stays_live() {
    let parts = Parts::new(blank());
    let (holders, names) = members(&parts, 3);
    let order = by_name(&names);
    let g = group(&parts, ANCHORED, 0, &names);
    let kept = pick(&names, &[order[1], order[2]]);
    assert_eq!(regroup(&parts, g, &[(0, kept.clone())]), vec![g]);
    let view = parts.home.view(MAIN, READER, None).unwrap();
    let mut expected = vec![holders[order[1]], holders[order[2]]];
    expected.sort_unstable();
    assert_eq!(view.group_members(g).unwrap(), expected);
    let next = regroup(
        &parts,
        g,
        &[
            (0, pick(&names, &[order[2]])),
            (0, pick(&names, &[order[1]])),
        ],
    );
    assert_eq!(next[1], g, "the moved anchor is the least remaining member");
}

#[test]
fn a_bounded_group_continues_on_the_side_sharing_most_of_its_members() {
    let parts = Parts::new(blank());
    let (_, names) = members(&parts, 5);
    let order = by_name(&names);
    let g = group(&parts, BOUNDED, 0, &names);
    let small = pick(&names, &[order[0]]);
    let large = pick(&names, &[order[1], order[2], order[3], order[4]]);
    let next = regroup(&parts, g, &[(0, small), (0, large)]);
    assert_eq!(
        next[1], g,
        "the anchor side is smaller; the boundary decides"
    );
}

#[test]
fn a_role_group_continues_only_on_a_uniquely_tagged_side() {
    let parts = Parts::new(blank());
    let (_, names) = members(&parts, 4);
    let g = group(&parts, ROLED, 7, &names);
    let next = regroup(
        &parts,
        g,
        &[(3, pick(&names, &[0, 1])), (7, pick(&names, &[2, 3]))],
    );
    assert_eq!(next[1], g);
    let twice = regroup(
        &parts,
        g,
        &[(7, pick(&names, &[2])), (7, pick(&names, &[3]))],
    );
    assert!(
        !twice.contains(&g),
        "two sides with its role leave no claim"
    );
    let view = parts.home.view(MAIN, READER, None).unwrap();
    match view.resolve(g, NameSelection::Exact).unwrap() {
        ResolvedName::Ambiguous { mut candidates } => {
            let mut expected = twice.clone();
            expected.sort_unstable();
            candidates.sort_unstable();
            assert_eq!(candidates, expected);
        }
        other => panic!("expected both role successors, got {other:?}"),
    }
}

#[test]
fn a_dissolved_group_revives_on_its_lineage_with_new_members() {
    for retire_members in [false, true] {
        revive_group(retire_members);
    }
}

fn revive_group(retire_members: bool) {
    let parts = Parts::new(blank());
    let (holders, names) = members(&parts, 3);
    let g = group(&parts, ANCHORED, 0, &names[..2]);
    parts.act(|tx| tx.dissolve_group(g));
    let view = parts.home.view(MAIN, READER, None).unwrap();
    assert!(matches!(
        view.resolve(g, NameSelection::Exact).unwrap(),
        ResolvedName::Retired { .. }
    ));
    drop(view);
    let spec = NameSpec::new(ANCHORED, b"pattern").role(0);
    if retire_members {
        parts.act(|tx| {
            tx.delete(holders[0])?;
            tx.delete(holders[1])
        });
        let mut reader = parts.home.begin(MAIN, Some(READER.into())).unwrap();
        assert!(matches!(
            reader.name_group(&spec, &names[2..]),
            Err(worth_relational::Error::DuplicateBirth { identity, .. }) if identity == g.id()
        ));
        drop(reader);
    }
    let revived = parts.act(|tx| tx.name_group(&spec, &names[2..]));
    assert_eq!(revived, (g, Birth::Restored));
    let view = parts.home.view(MAIN, READER, None).unwrap();
    assert_eq!(view.group_members(g).unwrap(), vec![holders[2]]);
}

#[test]
fn a_retired_group_resolves_by_carrier_to_the_successor_holding_that_member() {
    let parts = Parts::new(blank());
    let (holders, names) = members(&parts, 4);
    let g = group(&parts, ROLED, 7, &names);
    let next = regroup(
        &parts,
        g,
        &[(7, pick(&names, &[0, 1])), (7, pick(&names, &[2, 3]))],
    );
    let view = parts.home.view(MAIN, READER, None).unwrap();
    let carried = |carrier: usize| {
        let carriers = [holders[carrier]];
        view.resolve(g, NameSelection::BoundedByCarriers(&carriers))
            .unwrap()
    };
    assert_eq!(carried(1), ResolvedName::Exact(next[0]));
    assert_eq!(carried(2), ResolvedName::Exact(next[1]));
}

#[test]
fn a_spin_off_continues_under_the_role_its_producer_tagged_it_with() {
    let parts = Parts::new(blank());
    let (_, names) = members(&parts, 4);
    let g = group(&parts, ROLED, 7, &names);
    let next = regroup(
        &parts,
        g,
        &[(7, pick(&names, &[0, 1])), (3, pick(&names, &[2, 3]))],
    );
    let spin_off = next[1];
    assert_eq!(next[0], g);
    let again = regroup(
        &parts,
        spin_off,
        &[(5, pick(&names, &[2])), (3, pick(&names, &[3]))],
    );
    assert_eq!(
        again[1], spin_off,
        "the role-3 side continues the role-3 spin-off"
    );
}

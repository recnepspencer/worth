//! Names across a three-way merge: the holder index is derived from the
//! merged lineage records, never merged as rows, so after any resolution
//! every holder's name agrees with what its name resolves to, no holder is
//! left pointing at a name that moved away, and two live names claiming
//! one holder surface as a typed conflict the caller settles by side.

use cad_graph_court::READER;
use worth_home::{ForkNote, MergeOptions, ReplayActor};
use worth_id::{BranchId, EntityId};
use worth_relational::{
    ConflictKind, DurabilityPolicy, EntityName, NameInput, NameSelection, NameSpec, NamingBatch,
    OfEntity, Resolutions, ResolvedName, Side, SplitPosture, Tx, MAIN,
};

use super::part_graph::{blank, Parts, PARTS};
use super::unbounded_work;

fn spec(occurrence: &str) -> NameSpec {
    NameSpec::new(PARTS, occurrence.as_bytes())
}

fn on(
    parts: &Parts,
    branch: BranchId,
    action: impl FnOnce(&mut Tx) -> Result<(), worth_relational::Error>,
) {
    parts.home.act(branch, action).expect("the edit commits");
}

fn name(tx: &mut Tx, holder: EntityId, key: &str) -> Result<(), worth_relational::Error> {
    tx.name_entity(holder, &spec(key)).map(|_| ())
}

/// Merges `fork` into `MAIN`, settling every conflict for `side`; answers
/// the kinds of the conflicts it settled.
fn merge_preferring(parts: &Parts, fork: BranchId, side: Side) -> Vec<ConflictKind> {
    let preview = parts
        .home
        .preview_merge(MAIN, fork, &Resolutions::new(), &unbounded_work())
        .unwrap();
    let mut resolutions = Resolutions::new();
    for conflict in &preview.conflicts {
        resolutions.choose(conflict, side);
    }
    let options = MergeOptions {
        resolutions,
        ..MergeOptions::default()
    };
    parts.home.merge_branch(MAIN, fork, &options, None).unwrap();
    preview
        .conflicts
        .iter()
        .map(|conflict| conflict.kind())
        .collect()
}

/// Every holder's name resolves back to it; every holder without a name
/// can be given a fresh one.
fn holders_agree(parts: &Parts, holders: &[EntityId], names: &[EntityName]) {
    let view = parts.home.view(MAIN, READER, None).unwrap();
    for holder in holders {
        if let Some(held) = view.name_of(*holder).unwrap() {
            let resolved = view.resolve(held, NameSelection::Exact).unwrap();
            assert_eq!(resolved, ResolvedName::Exact(*holder));
        }
    }
    for held in names {
        if let ResolvedName::Exact(holder) = view.resolve(*held, NameSelection::Exact).unwrap() {
            assert_eq!(view.name_of(holder).unwrap(), Some(*held));
        }
    }
    drop(view);
    for (at, holder) in holders.iter().enumerate() {
        let view = parts.home.view(MAIN, READER, None).unwrap();
        if view.name_of(*holder).unwrap().is_none() {
            drop(view);
            let fresh = format!("fresh-{at}");
            on(parts, MAIN, |tx| name(tx, *holder, &fresh));
        }
    }
}

fn named(parts: &Parts, holder: EntityId, key: &str) -> EntityName {
    parts.act(|tx| Ok(tx.name_entity(holder, &spec(key))?.0))
}

fn fork(parts: &Parts) -> BranchId {
    parts
        .home
        .fork(MAIN, DurabilityPolicy::MemoryOnly, ForkNote::None)
        .unwrap()
}

#[test]
fn a_kept_split_against_a_moved_name_leaves_no_holder_on_the_losing_side() {
    let parts = Parts::new(blank());
    let holders = parts.parts(4);
    let held = named(&parts, holders[0], "slot");
    let fork = fork(&parts);
    on(&parts, MAIN, |tx| {
        let mut batch = NamingBatch::<OfEntity>::new();
        batch.preserve(NameInput::Existing(held), holders[1]);
        tx.name(&batch).map(|_| ())
    });
    on(&parts, fork, |tx| {
        let mut batch = NamingBatch::<OfEntity>::new();
        let sides = [(0, holders[2]), (1, holders[3])];
        batch.split(
            NameInput::Existing(held),
            SplitPosture::KeepParent { keep: 0 },
            &sides,
        );
        tx.name(&batch).map(|_| ())
    });
    merge_preferring(&parts, fork, Side::Target);
    holders_agree(&parts, &holders, &[held]);
}

#[test]
fn an_occurrence_collision_settled_for_the_target_frees_the_sources_holder() {
    let parts = Parts::new(blank());
    let holders = parts.parts(2);
    let fork = fork(&parts);
    on(&parts, MAIN, |tx| name(tx, holders[0], "hub"));
    on(&parts, fork, |tx| name(tx, holders[1], "hub"));
    let kinds = merge_preferring(&parts, fork, Side::Target);
    assert!(kinds.contains(&ConflictKind::OccurrenceCollision));
    let view = parts.home.view(MAIN, READER, None).unwrap();
    assert_eq!(view.name_of(holders[1]).unwrap(), None);
    drop(view);
    holders_agree(&parts, &holders, &[]);
}

#[test]
fn two_live_names_claiming_one_holder_conflict_and_the_losing_name_retires() {
    let parts = Parts::new(blank());
    let holder = parts.parts(1)[0];
    let fork = fork(&parts);
    let name_on = |branch: BranchId, key: &str| {
        let named = parts
            .home
            .act(branch, |tx| tx.name_entity(holder, &spec(key)));
        named.unwrap().0 .0
    };
    let (target, source) = (name_on(MAIN, "a"), name_on(fork, "b"));
    let kinds = merge_preferring(&parts, fork, Side::Source);
    assert_eq!(kinds, vec![ConflictKind::HolderCollision]);
    let view = parts.home.view(MAIN, READER, None).unwrap();
    assert_eq!(view.name_of(holder).unwrap(), Some(source));
    let lost = view.resolve(target, NameSelection::Exact).unwrap();
    assert!(matches!(lost, ResolvedName::Retired { .. }));
    let kept = view.resolve(source, NameSelection::Exact).unwrap();
    assert_eq!(kept, ResolvedName::Exact(holder));
}

#[test]
fn a_cherry_picked_retirement_cannot_rebase_past_its_predicted_clock() {
    let parts = Parts::new(blank());
    let holders = parts.parts(5);
    let parent = named(&parts, holders[0], "parent");
    let fork = fork(&parts);
    on(&parts, fork, |tx| name(tx, holders[3], "ahead"));
    on(&parts, fork, |tx| {
        let mut batch = NamingBatch::<OfEntity>::new();
        batch.split(
            NameInput::Existing(parent),
            SplitPosture::MintNew,
            &[(0, holders[1]), (1, holders[2])],
        );
        tx.name(&batch).map(drop)
    });
    let picked = parts.home.branch(fork).unwrap().head();
    let mut race = |_: &mut Tx| {
        on(&parts, MAIN, |tx| name(tx, holders[4], "intervening"));
        Ok(())
    };
    let result = parts
        .home
        .cherry_pick(MAIN, picked, ReplayActor::System, Some(&mut race));
    assert!(
        matches!(
            result,
            Err(worth_relational::Error::HeadMoved { branch: MAIN, .. })
        ),
        "{result:?}"
    );
    let view = parts.home.view(MAIN, READER, None).unwrap();
    assert_eq!(view.name_of(holders[0]).unwrap(), Some(parent));
    assert!(view.name_of(holders[4]).unwrap().is_some());
    parts
        .home
        .cherry_pick(MAIN, picked, ReplayActor::System, None)
        .unwrap();
    assert_eq!(
        parts
            .home
            .view(MAIN, READER, None)
            .unwrap()
            .name_of(holders[0])
            .unwrap(),
        None
    );
}

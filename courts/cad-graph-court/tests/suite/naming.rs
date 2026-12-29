//! Persistent names on a parts graph: 32-byte identities minted from
//! authored inputs alone, lineages through splits and merges whose
//! declared postures are checked against what the commit did, the
//! three-way birth law, resolution an audience can only see through, and
//! a derived producer that re-evaluates only when its name's lineage moves.

use std::sync::{Arc, Mutex};

use cad_graph_court::READER;
use worth_id::EntityId;
use worth_relational::{
    Birth, EntityName, Error, LineageOp, MergePosture, NameInput, NameSelection, NameSpec,
    NamingBatch, OfEntity, OfRelation, RelationEdge, ResolvedName, SplitPosture, MAIN,
};
use worth_value::PersistentNameId;

use super::part_graph::{
    blank, named_part, part, root_of, Parts, ADMIN, HIDDEN, LINK, PARTS, SEEN,
};

fn spec(occurrence: &str) -> NameSpec {
    NameSpec::new(PARTS, occurrence.as_bytes())
}

fn entities() -> NamingBatch<OfEntity> {
    NamingBatch::new()
}

/// Names `holder` by `occurrence`, committed.
fn named(parts: &Parts, holder: EntityId, occurrence: &str) -> EntityName {
    parts.act(|tx| Ok(tx.name_entity(holder, &spec(occurrence))?.0))
}

/// Splits `name` among `holders` (discriminators 0, 1, ...), committed.
fn split(
    parts: &Parts,
    name: EntityName,
    posture: SplitPosture,
    holders: &[EntityId],
) -> Vec<EntityName> {
    let sides: Vec<(u64, EntityId)> = (0..).zip(holders.iter().copied()).collect();
    parts.act(|tx| {
        let mut batch = entities();
        batch.split(NameInput::Existing(name), posture, &sides);
        Ok(tx.name(&batch)?.remove(0))
    })
}

fn resolve(
    parts: &Parts,
    who: EntityId,
    name: EntityName,
    selection: NameSelection<'_>,
) -> ResolvedName<EntityId> {
    let view = parts.home.view(MAIN, who, None).unwrap();
    view.resolve(name, selection).unwrap()
}

fn sorted(mut entities: Vec<EntityId>) -> Vec<EntityId> {
    entities.sort_unstable();
    entities
}

#[test]
fn a_sixty_four_deep_split_chain_mints_thirty_two_byte_names_and_resolves_every_leaf() {
    let parts = Parts::new(blank());
    let holders = parts.parts(129);
    let (root, last) = parts.act(|tx| {
        let mut batch = entities();
        let mut op = batch.birth(holders[0], spec("bore"));
        for depth in 0..64 {
            let sides = [(0, holders[1 + 2 * depth]), (1, holders[2 + 2 * depth])];
            let parent = NameInput::Minted { op, part: 0 };
            op = batch.split(parent, SplitPosture::MintNew, &sides);
        }
        let minted = tx.name(&batch)?;
        Ok((minted[0][0], minted[64][0]))
    });
    assert_eq!(root.id().to_bytes().len(), PersistentNameId::WIRE_BYTES);
    let leaves = (0..64).map(|d| holders[2 + 2 * d]).chain([holders[127]]);
    match resolve(&parts, READER, root, NameSelection::AllDescendants) {
        ResolvedName::Plural(found) => assert_eq!(sorted(found), sorted(leaves.collect())),
        other => panic!("expected every leaf, got {other:?}"),
    }
    assert!(matches!(
        resolve(&parts, READER, root, NameSelection::Exact),
        ResolvedName::Ambiguous { candidates } if candidates.len() == 65
    ));
    assert_eq!(
        resolve(&parts, READER, root, NameSelection::KeepSide(0)),
        ResolvedName::Exact(holders[127])
    );
    let lineage = parts.act(|tx| tx.lineage(last));
    assert_eq!(
        (lineage.op(), lineage.discriminator()),
        (LineageOp::Split, Some(0))
    );
    assert_eq!(lineage.parents().len(), 1);
}

#[test]
fn two_homes_mint_identical_names_whatever_order_they_allocate_entities_in() {
    let mint = |reversed: bool, filler: usize| {
        let parts = Parts::new(blank());
        parts.parts(filler);
        let mut holders = parts.parts(4);
        if reversed {
            holders.reverse();
        }
        let a = named(&parts, holders[0], "flange");
        let b = named(&parts, holders[1], "web");
        let pieces = split(&parts, a, SplitPosture::MintNew, &holders[2..4]);
        (a, b, pieces)
    };
    let first = mint(false, 0);
    assert_ne!(first.0, first.1, "distinct occurrences mint distinct names");
    assert_eq!(first, mint(true, 7));
}

#[test]
fn a_split_whose_declared_posture_contradicts_its_holders_refuses_whole() {
    let parts = Parts::new(blank());
    let holders = parts.parts(3);
    let name = named(&parts, holders[0], "slot");
    let mut tx = parts.home.begin(MAIN, None).unwrap();
    let mut batch = entities();
    let sides = [(0, holders[0]), (1, holders[1])];
    batch.split(NameInput::Existing(name), SplitPosture::MintNew, &sides);
    tx.name(&batch).unwrap();
    assert!(matches!(
        parts.home.commit(tx).into_result(),
        Err(Error::LineagePostureMismatch { identity }) if identity == name.id()
    ));
    let kept = split(
        &parts,
        name,
        SplitPosture::KeepParent { keep: 1 },
        &holders[1..3],
    );
    assert_eq!(
        kept[1], name,
        "the kept side continues the parent's identity"
    );
    let view = parts.home.view(MAIN, READER, None).unwrap();
    assert_eq!(view.name_of(holders[2]).unwrap(), Some(name));
    assert_eq!(view.name_of(holders[0]).unwrap(), None);
}

#[test]
fn a_merge_keeper_outside_the_merged_names_refuses_and_a_kept_merge_continues_it() {
    let parts = Parts::new(blank());
    let holders = parts.parts(4);
    let [a, b, c] = [("a", 0), ("b", 1), ("c", 2)].map(|(key, at)| named(&parts, holders[at], key));
    let merge = |keeper: EntityName| {
        let mut batch = entities();
        let inputs = [NameInput::Existing(a), NameInput::Existing(b)];
        let posture = MergePosture::KeepParent(NameInput::Existing(keeper));
        batch.merge(&inputs, posture, holders[3]);
        parts.home.act(MAIN, |tx| Ok(tx.name(&batch)?.remove(0)))
    };
    assert!(matches!(merge(c), Err(Error::InvalidMergeKeeper { keeper }) if keeper == c.id()));
    assert_eq!(merge(b).unwrap().0, vec![b]);
    let exact = ResolvedName::Exact(holders[3]);
    assert_eq!(resolve(&parts, READER, a, NameSelection::Exact), exact);
    assert_eq!(resolve(&parts, READER, b, NameSelection::Exact), exact);
}

#[test]
fn relation_names_split_onto_new_edges_and_resolve_by_their_carriers() {
    let parts = Parts::new(blank());
    let holders = parts.parts(3);
    let edge = |to: usize| RelationEdge::new(LINK, holders[0], holders[to]);
    let (name, sides) = parts.act(|tx| {
        for to in 1..3 {
            tx.relate(LINK, holders[0], holders[to])?;
        }
        let mut batch = NamingBatch::<OfRelation>::new();
        let born = batch.birth(edge(1), spec("rib"));
        let parent = NameInput::Minted { op: born, part: 0 };
        batch.split(
            parent,
            SplitPosture::KeepParent { keep: 0 },
            &[(0, edge(1)), (1, edge(2))],
        );
        let minted = tx.name(&batch)?;
        Ok((minted[born][0], minted[1].clone()))
    });
    assert_eq!(sides[0], name);
    let view = parts.home.view(MAIN, READER, None).unwrap();
    assert_eq!(view.relation_name_of(edge(2)).unwrap(), Some(sides[1]));
    let carried = view.resolve(sides[1], NameSelection::BoundedByCarriers(&[holders[2]]));
    assert_eq!(carried.unwrap(), ResolvedName::Exact(edge(2)));
}

#[test]
fn a_birth_is_fresh_preserved_in_its_own_commit_restored_later_and_duplicate_while_live() {
    let parts = Parts::new(blank());
    let (entity, name, birth) = parts.act(|tx| named_part(tx, &spec("boss")));
    assert_eq!(birth, Birth::Fresh);
    let other = parts.parts(1)[0];
    let duplicate = parts
        .home
        .act(MAIN, |tx| tx.name_entity(other, &spec("boss")));
    assert!(matches!(
        duplicate,
        Err(Error::DuplicateBirth { identity, .. }) if identity == name.id()
    ));
    let retire = |tx: &mut worth_relational::Tx| {
        let mut batch = entities();
        batch.retire(NameInput::Existing(name));
        tx.name(&batch)?;
        tx.delete(entity)
    };
    let preserved = parts.act(|tx| {
        retire(tx)?;
        named_part(tx, &spec("boss"))
    });
    assert_eq!((preserved.1, preserved.2), (name, Birth::Preserved));
    assert_ne!(
        preserved.0, entity,
        "a same-commit rebirth continues on a new entity"
    );
    parts.act(|tx| {
        let mut batch = entities();
        batch.retire(NameInput::Existing(name));
        tx.name(&batch)?;
        tx.delete(preserved.0)
    });
    assert!(matches!(
        resolve(&parts, READER, name, NameSelection::Exact),
        ResolvedName::Retired { .. }
    ));
    let restored = parts.act(|tx| named_part(tx, &spec("boss")));
    assert_eq!(restored, (preserved.0, name, Birth::Restored));
    assert_eq!(
        resolve(&parts, READER, name, NameSelection::Exact),
        ResolvedName::Exact(preserved.0)
    );
}

#[test]
fn an_undo_of_a_retirement_brings_the_name_back_on_its_exact_entity() {
    let parts = Parts::new(blank());
    let (entity, name, _) = parts.act(|tx| named_part(tx, &spec("lug")));
    parts.act(|tx| {
        let mut batch = entities();
        batch.retire(NameInput::Existing(name));
        tx.name(&batch)?;
        tx.delete(entity)
    });
    parts
        .home
        .undo(&parts.home.expected_head(MAIN).unwrap(), None)
        .unwrap();
    let view = parts.home.view(MAIN, READER, None).unwrap();
    assert_eq!(view.name_of(entity).unwrap(), Some(name));
    assert_eq!(
        view.resolve(name, NameSelection::Exact).unwrap(),
        ResolvedName::Exact(entity)
    );
}

#[test]
fn a_reopened_home_verifies_its_own_names_and_refuses_forged_bytes() {
    let parts = Parts::new(blank());
    let holder = parts.parts(1)[0];
    let name = named(&parts, holder, "pocket");
    let parts = parts.crash_and_reopen();
    let view = parts.home.view(MAIN, READER, None).unwrap();
    assert_eq!(
        view.verify_name::<OfEntity>(name.id().to_bytes()).unwrap(),
        name
    );
    let mut forged = name.id().to_bytes();
    forged[0] ^= 1;
    assert!(matches!(
        view.verify_name::<OfEntity>(forged),
        Err(Error::UnknownName(_))
    ));
    assert!(view
        .verify_name::<OfRelation>(name.id().to_bytes())
        .is_err());
}

#[test]
fn a_reader_resolves_only_through_holders_it_may_see() {
    let parts = Parts::new(blank());
    let (root, hidden) = parts.act(|tx| Ok((part(tx, SEEN)?, part(tx, HIDDEN)?)));
    let shown = parts.parts(2);
    let name = named(&parts, root, "hole");
    split(
        &parts,
        name,
        SplitPosture::MintNew,
        &[shown[0], hidden, shown[1]],
    );
    assert!(matches!(
        resolve(&parts, ADMIN, name, NameSelection::Exact),
        ResolvedName::Ambiguous { candidates } if candidates.len() == 3
    ));
    match resolve(&parts, READER, name, NameSelection::Exact) {
        ResolvedName::Ambiguous { candidates } => {
            assert_eq!(sorted(candidates), sorted(shown.clone()));
        }
        other => panic!("expected the two visible candidates, got {other:?}"),
    }
    assert_eq!(
        resolve(&parts, ADMIN, name, NameSelection::KeepSide(1)),
        ResolvedName::Exact(hidden)
    );
    match resolve(&parts, READER, name, NameSelection::KeepSide(1)) {
        ResolvedName::Ambiguous { candidates } => assert_eq!(sorted(candidates), sorted(shown)),
        other => panic!("a withheld side must not resolve, got {other:?}"),
    }
    let view = parts.home.view(MAIN, READER, None).unwrap();
    assert_eq!(view.name_of(hidden).unwrap(), None);
}

#[test]
fn a_producer_resolving_a_name_reevaluates_only_when_that_lineage_moves() {
    let held: Arc<Mutex<Option<EntityName>>> = Arc::default();
    let watched = held.clone();
    let parts = Parts::new(Arc::new(move |reads, label| {
        root_of(reads, label)?;
        let Some(name) = *watched.lock().unwrap() else {
            return Ok(0);
        };
        Ok(match reads.resolve(name, NameSelection::AllDescendants)? {
            ResolvedName::Exact(_) => 1,
            ResolvedName::Plural(found) => found.len() as i64,
            _ => -1,
        })
    }));
    let holders = parts.parts(5);
    let name = named(&parts, holders[0], "chamfer");
    *held.lock().unwrap() = Some(name);
    let label = parts.label(holders[0]);
    assert_eq!(parts.shown(label), 1);
    let before = parts.calls();
    named(&parts, holders[4], "fillet");
    assert_eq!(parts.calls(), before, "another name's lineage is not read");
    split(&parts, name, SplitPosture::MintNew, &holders[1..4]);
    assert_eq!(parts.calls(), before + 1);
    assert_eq!(parts.shown(label), 3);
}

mod scaling;

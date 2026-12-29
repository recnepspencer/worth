//! Only live entities accept writes. Deletion conflicts with an edit on a fork.
use worth_home::ForkNote;
use worth_id::EntityId;
use worth_relational::{
    ConflictKind, DurabilityPolicy, Error, HomeLifecycle, Resolutions, Tx, MAIN,
};
use worth_value::Value;

use super::super::unbounded_work;
use super::world::{World, GRANTED, ITEM, VALUE};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EntityLifecycle {
    Absent,
    Live,
    Deleted,
}

fn write(tx: &mut Tx, entity: EntityId, value: i64) -> Result<(), Error> {
    tx.put(entity, VALUE, vec![Value::Int(value)])
}

/// An entity of `world` in `stage` on `MAIN`.
fn in_stage(world: &World, stage: EntityLifecycle) -> EntityId {
    match stage {
        EntityLifecycle::Absent => EntityId::new(ITEM, 999, 0),
        EntityLifecycle::Live => world.item,
        EntityLifecycle::Deleted => {
            let item = world.item;
            world.home.act(MAIN, |tx| tx.delete(item)).unwrap();
            item
        }
    }
}

/// Edits `entity` on a fork, puts it in `stage` on `MAIN` (editing it
/// there when live), and answers the conflict a merge of the fork meets.
fn concurrent_edit(stage: EntityLifecycle) -> Option<ConflictKind> {
    let world = World::new(HomeLifecycle::Open, GRANTED);
    let fork = world
        .home
        .fork(MAIN, DurabilityPolicy::MemoryOnly, ForkNote::None)
        .unwrap();
    let entity = match stage {
        EntityLifecycle::Absent => return None,
        EntityLifecycle::Live | EntityLifecycle::Deleted => world.item,
    };
    world.home.act(fork, |tx| write(tx, entity, 40)).unwrap();
    in_stage(&world, stage);
    if stage == EntityLifecycle::Live {
        world.home.act(MAIN, |tx| write(tx, entity, 41)).unwrap();
    }
    let preview = world
        .home
        .preview_merge(MAIN, fork, &Resolutions::new(), &unbounded_work());
    let conflicts = preview.unwrap().conflicts;
    let kinds: Vec<ConflictKind> = conflicts
        .iter()
        .filter(|conflict| conflict.entity() == entity)
        .map(|conflict| conflict.kind())
        .collect();
    kinds.first().copied()
}

#[test]
fn only_live_entities_accept_writes_and_deletions_conflict_with_edits() {
    use EntityLifecycle::{Absent, Deleted, Live};
    for (stage, expected) in [
        (Absent, None),
        (Live, Some(ConflictKind::BothModified)),
        (Deleted, Some(ConflictKind::ModifyDelete)),
    ] {
        let world = World::new(HomeLifecycle::Open, GRANTED);
        let entity = in_stage(&world, stage);
        let written = world.home.act(MAIN, |tx| write(tx, entity, 7));
        let writability = match written {
            Ok(_) => true,
            Err(Error::UnknownEntity(at)) if at == entity => false,
            Err(other) => panic!("{stage:?} refused a write as {other:?}"),
        };

        assert_eq!(writability, stage == Live, "{stage:?}");
        assert_eq!(concurrent_edit(stage), expected, "{stage:?}");
    }
}

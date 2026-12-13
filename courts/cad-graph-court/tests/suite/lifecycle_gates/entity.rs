//! What each stage of `EntityLifecycle::ALL` admits is what an entity in
//! that stage does: writes, and the conflict a concurrent edit on another
//! branch meets when the two merge.

use worth_home::ForkNote;
use worth_id::EntityId;
use worth_relational::{
    ConflictKind, DurabilityPolicy, EditConflict, EntityLifecycle, Error, HomeLifecycle,
    Resolutions, Tx, Writability, MAIN,
};
use worth_value::Value;

use super::world::{World, GRANTED, ITEM, VALUE};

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
fn concurrent_edit(stage: EntityLifecycle) -> EditConflict {
    let world = World::new(HomeLifecycle::Open, GRANTED);
    let fork = world
        .home
        .fork(MAIN, DurabilityPolicy::MemoryOnly, ForkNote::None)
        .unwrap();
    let entity = match stage {
        EntityLifecycle::Absent => return EditConflict::NothingToEdit,
        EntityLifecycle::Live | EntityLifecycle::Deleted => world.item,
    };
    world.home.act(fork, |tx| write(tx, entity, 40)).unwrap();
    in_stage(&world, stage);
    if stage == EntityLifecycle::Live {
        world.home.act(MAIN, |tx| write(tx, entity, 41)).unwrap();
    }
    let preview = world.home.preview_merge(MAIN, fork, &Resolutions::new());
    let conflicts = preview.unwrap().conflicts;
    let kinds: Vec<ConflictKind> = conflicts
        .iter()
        .filter(|conflict| conflict.entity() == entity)
        .map(|conflict| conflict.kind())
        .collect();
    match kinds.as_slice() {
        [kind, ..] => EditConflict::Conflicts(*kind),
        [] => EditConflict::NothingToEdit,
    }
}

#[test]
fn each_entity_stage_admits_the_writes_and_meets_the_conflicts_its_spec_states() {
    for &stage in EntityLifecycle::ALL {
        let world = World::new(HomeLifecycle::Open, GRANTED);
        let entity = in_stage(&world, stage);
        let written = world.home.act(MAIN, |tx| write(tx, entity, 7));
        let writability = match written {
            Ok(_) => Writability::Writable,
            Err(Error::UnknownEntity(at)) if at == entity => Writability::Refused,
            Err(other) => panic!("{stage:?} refused a write as {other:?}"),
        };
        let spec = stage.spec();
        assert_eq!(writability, spec.writable, "{stage:?}");
        assert_eq!(concurrent_edit(stage), spec.concurrent_edit, "{stage:?}");
    }
}

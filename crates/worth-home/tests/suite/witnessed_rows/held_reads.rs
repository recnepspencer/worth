//! A read of a settled row is released only while each witness may still be
//! read, where the head has it.

use worth_home::ReleaseFence;
use worth_relational::ReadView;

use super::*;

/// The reader's view, once it has read the settled row through it.
fn held(world: &World) -> ReadView {
    let view = world.view();
    let rows = view.entities(PAIR, None).unwrap();
    assert_eq!(rows.len(), 1, "the reader sees the row it holds");
    let gap = view.get(rows[0], GAP).unwrap().unwrap();
    assert_eq!(gap.field(0).and_then(|f| f.value()), Some(&Value::UInt(7)));
    view
}

fn released(world: &World, fence: ReleaseFence<'_>) -> bool {
    match (world.home).release_after(fence, None, || Ok::<_, Error>(())) {
        Ok(()) => true,
        Err(Error::ReleaseUnavailable) => false,
        Err(other) => panic!("{other}"),
    }
}

/// Whether the read is released, as an observed one and as a memo's.
fn releases(world: &World, view: &ReadView) -> bool {
    let direct = released(world, ReleaseFence::Views(&[view]));
    let memoized = released(
        world,
        ReleaseFence::Memo {
            observed: &[],
            cached: &[view],
        },
    );
    assert_eq!(
        direct, memoized,
        "a memo's evidence is judged like a read's"
    );
    direct
}

fn readable() -> World {
    let world = world(false);
    world.admit(&[OWNERS[0], OWNERS[1], OWNERS[2], APART]);
    world
}

#[test]
fn a_retracted_row_releases_and_a_revoked_witness_refuses() {
    let world = readable();
    let view = held(&world);
    world.act(|tx| tx.remove(world.parts[0], MEETS));
    assert!(world.settled().is_empty(), "the head retracted the row");
    assert!(releases(&world, &view));

    let world = readable();
    let view = held(&world);
    world.revoke(OWNERS[1]);
    assert!(!releases(&world, &view));
}

#[test]
fn a_held_read_follows_its_witness_to_where_the_head_has_it() {
    for (witness, home) in OWNERS.into_iter().enumerate() {
        let world = readable();
        let view = held(&world);
        let posture = world.home.posture(MAIN, READER).unwrap();
        let place = |scope| {
            world.act(|tx| tx.move_scope(world.parts[witness], scope));
            assert_eq!(world.home.posture(MAIN, READER).unwrap(), posture);
        };
        assert!(releases(&world, &view));
        place(APART);
        assert!(releases(&world, &view), "witness {witness} is still read");
        place(DENIED);
        assert!(
            !releases(&world, &view),
            "witness {witness} left its reader"
        );
        place(home);
        assert!(releases(&world, &view), "witness {witness} came back");
    }
}

#[test]
fn a_witness_deleted_at_the_head_is_judged_where_it_was_read() {
    let world = readable();
    let view = held(&world);
    world.act(|tx| tx.delete(world.parts[2]));
    assert!(world.settled().is_empty(), "the row left with its witness");
    assert!(releases(&world, &view));
    world.revoke(OWNERS[2]);
    assert!(!releases(&world, &view));
}

#[test]
fn an_older_commit_hides_the_row_once_a_witness_is_out_of_reach() {
    let world = readable();
    let commit = held(&world).commit();
    let rows = || {
        let view = world.home.view(MAIN, READER, Some(commit)).unwrap();
        view.entities(PAIR, None).unwrap().len()
    };
    world.act(|tx| tx.remove(world.parts[0], MEETS));
    assert_eq!(rows(), 1, "history keeps what the head retracted");
    world.act(|tx| tx.move_scope(world.parts[1], DENIED));
    assert_eq!(rows(), 0);
    world.act(|tx| tx.move_scope(world.parts[1], APART));
    assert_eq!(rows(), 1);
}

#[test]
fn settling_rows_nobody_told_of_moves_no_readers_authority() {
    let world = readable();
    let view = held(&world);
    let posture = world.home.posture(MAIN, READER).unwrap();
    let hidden = world.act(|tx| {
        (0..1_000)
            .map(|gap| {
                let mut create = || tx.create(PART, 4, DENIED);
                let parts = [create()?, create()?, create()?];
                meet(tx, parts, gap)?;
                Ok(parts[0])
            })
            .collect::<Result<Vec<_>, Error>>()
    });
    let same = |stage: &str| {
        let now = world.view();
        assert_eq!(
            world.home.posture(MAIN, READER).unwrap(),
            posture,
            "{stage}"
        );
        assert_eq!(now.relation_epoch(), view.relation_epoch(), "{stage}");
        assert_eq!(now.entities(PAIR, None).unwrap().len(), 1, "{stage}");
        assert!(releases(&world, &view), "{stage}");
    };
    same("settled");
    world.act(|tx| hidden.iter().try_for_each(|&part| tx.remove(part, MEETS)));
    same("retracted");
    world.act(|tx| tx.move_scope(world.parts[0], APART));
    assert_ne!(world.view().relation_epoch(), view.relation_epoch());
}

//! What a settled row is recorded by, and what may never happen to it.

use std::collections::BTreeSet;

use worth_relational::{cell, NameSpec, NamingScheme, RowKey, Scope, SystemCluster, PRESENCE};

use super::*;

fn list(row: EntityId) -> RowKey {
    RowKey::system(SystemCluster::Witnesses, row, PRESENCE)
}

fn witnesses(world: &World, row: EntityId) -> Option<Vec<Value>> {
    let tx = world.home.begin(MAIN, None).unwrap();
    let list = tx.branch_draft().base().get(&list(row)).unwrap()?;
    Some(list.cell().fields().unwrap().to_vec())
}

fn records(home: &Home) -> usize {
    let tx = home.begin(MAIN, None).unwrap();
    let every = RowKey::cluster_range(Scope::Branch, SystemCluster::Witnesses.id());
    let mut count = 0;
    let rows = tx.branch_draft().base();
    rows.scan(&every, |_, _| count += 1).unwrap();
    count
}

fn sorted(parts: impl IntoIterator<Item = EntityId>) -> Vec<Value> {
    let parts: BTreeSet<_> = parts.into_iter().collect();
    parts.into_iter().map(Value::Entity).collect()
}

/// Parts of all three owners, settled into one row in one commit.
fn settled_in(home: &Home) -> [EntityId; 3] {
    let made = home.act(MAIN, |tx| {
        let parts = one_of_each(tx)?;
        meet(tx, parts, 7).map(|()| parts)
    });
    made.unwrap().0
}

#[test]
fn a_row_lists_every_witness_and_each_names_it_back() {
    let world = world(false);
    let row = world.pair();
    assert_eq!(witnesses(&world, row), Some(sorted(world.parts)));
    assert_eq!(records(&world.home), 4);
    world.act(|tx| tx.remove(world.parts[0], MEETS));
    assert_eq!(records(&world.home), 0);
}

#[test]
fn a_home_that_settles_nothing_writes_no_witness_record() {
    assert_eq!(records(&world(true).home), 0);
}

#[test]
fn another_witness_makes_another_row_and_another_value_does_not() {
    let world = world(false);
    let first = world.pair();
    world.act(|tx| meet(tx, world.parts, 8));
    assert_eq!(world.pair(), first);
    let other = world.act(|tx| {
        let other = tx.create(PART, 4, OWNERS[2])?;
        meet(tx, [world.parts[0], world.parts[1], other], 8)?;
        Ok(other)
    });
    let second = world.pair();
    assert_ne!(second, first);
    assert_eq!(witnesses(&world, first), None);
    let expected = sorted([world.parts[0], world.parts[1], other]);
    assert_eq!(witnesses(&world, second), Some(expected));
}

#[test]
fn witnesses_changed_under_a_standing_row_are_corruption() {
    let world = world(false);
    let row = world.pair();
    let fewer = sorted([world.parts[0], world.parts[1]]);
    let changed = (world.home).act(MAIN, |tx| {
        tx.edit_draft().put(list(row), cell(fewer.clone()))
    });
    let expected = Error::Corrupt("a settled row changed its witnesses");
    assert_eq!(changed.map(drop), Err(expected));
    assert_eq!(witnesses(&world, row), Some(sorted(world.parts)));
}

#[test]
fn half_a_record_is_refused() {
    let world = world(false);
    let row = world.pair();
    let back = |witness| {
        RowKey::system(SystemCluster::Witnesses, witness, SchemaAspectId::new(1)).with_item(row)
    };
    let torn = (world.home).act(MAIN, |tx| tx.edit_draft().delete(back(world.parts[1])));
    assert!(
        matches!(torn, Err(Error::DanglingReference { .. })),
        "{torn:?}"
    );
    let stray = world.act(|tx| tx.create(PART, 4, OWNERS[0]));
    let added = (world.home).act(MAIN, |tx| {
        tx.edit_draft().put(back(stray), cell(Vec::new()))
    });
    assert!(
        matches!(added, Err(Error::DanglingReference { .. })),
        "{added:?}"
    );
}

#[test]
fn no_grant_name_or_authored_row_reaches_the_settled_partition() {
    let home = opened(parts(false).naming(NamingScheme::new(1)));
    let parts = settled_in(&home);
    let world = World { home, parts };
    let row = world.pair();
    for target in [
        GrantTarget::Scope(ScopeKey::WITNESSED),
        GrantTarget::Entity(row),
    ] {
        let id = EntityId::new(TableId::new(96), 99, 0);
        let grant = Grant::allow(id, READER, Rights::of(&[Ability::Read]), target);
        let granted = world.home.act(MAIN, |tx| tx.grant(&grant));
        assert!(matches!(granted, Err(Error::Schema(_))), "{granted:?}");
    }
    let named = (world.home).act(MAIN, |tx| tx.name_entity(row, &NameSpec::new(1, b"pair")));
    assert!(matches!(named, Err(Error::Naming(_))), "{named:?}");
    let authored = (world.home).act(MAIN, |tx| tx.create(PART, 4, ScopeKey::WITNESSED));
    assert!(authored.is_err(), "{authored:?}");
    let moved = (world.home).act(MAIN, |tx| tx.move_scope(parts[0], ScopeKey::WITNESSED));
    assert!(moved.is_err(), "{moved:?}");
}

#[test]
fn settled_rows_and_their_readers_survive_reopening() {
    let (disk, clock) = (RamDisk::new(), clock());
    let schema = || parts(false).build().unwrap();
    let home = open(&disk, schema(), &clock);
    let parts = settled_in(&home);
    home.checkpoint().unwrap();
    drop(home);
    let home = open(&disk, schema(), &clock);
    let world = World { home, parts };
    world.admit(&OWNERS);
    assert_eq!(world.settled().len(), 1);
    world.act(|tx| tx.move_scope(parts[1], DENIED));
    assert!(world.settled().is_empty());
}

#[test]
fn a_settled_witness_stands_for_the_authored_rows_behind_it() {
    const NOTICE: TableId = TableId::new(33);
    const TOLD: SchemaAspectId = SchemaAspectId::new(4);
    const TEXT: SchemaAspectId = SchemaAspectId::new(5);
    let notice = DerivedDecl::tracked(TOLD, |reads, pair| {
        let gap = reads.get(pair, GAP)?.map(|gap| gap.to_vec());
        let fields = vec![(TEXT, gap.unwrap_or_default())];
        reads.emit_witnessed(NOTICE, InlineBytes::default(), fields, BTreeSet::new())?;
        Ok(DerivedOutput::Absent)
    });
    let schema = parts(false)
        .table(NOTICE)
        .aspect(AspectDecl::field(TOLD, PAIR, FieldPolicy::Open))
        .aspect(AspectDecl::field(TEXT, NOTICE, FieldPolicy::Open))
        .derived(notice.emits(NOTICE).witnessed_rows());
    let home = opened(schema);
    let parts = settled_in(&home);
    let world = World { home, parts };
    world.admit(&OWNERS);
    let notices = world.view().entities(NOTICE, None).unwrap();
    assert_eq!(notices.len(), 1);
    assert_eq!(witnesses(&world, notices[0]), Some(sorted(world.parts)));
    world.act(|tx| tx.move_scope(world.parts[2], DENIED));
    assert!(world.view().entities(NOTICE, None).unwrap().is_empty());
}

#[test]
fn authored_rows_without_a_producer_never_create_witness_records() {
    let home = opened(Schema::builder().table(PART));
    home.act(MAIN, one_of_each).unwrap();
    assert_eq!(records(&home), 0);
}

#[test]
fn a_path_waits_for_a_computed_field_before_publishing_its_row() {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    let attempts = Arc::new(AtomicUsize::new(0));
    let runs = attempts.clone();
    let path = DerivedDecl::tracked(OUTPUT, move |reads, root| {
        runs.fetch_add(1, Ordering::Relaxed);
        let value = match reads
            .path_field(root, MEETS)
            .map(|cell| cell.and_then(|v| v.first().cloned()))
        {
            Ok(Some(value)) => value,
            Ok(None) => return Ok(DerivedOutput::Absent),
            Err(error) => Value::text(error.into_refusal()?),
        };
        reads.emit_witnessed(
            PAIR,
            InlineBytes::default(),
            vec![(GAP, vec![value])],
            BTreeSet::new(),
        )?;
        Ok(DerivedOutput::Absent)
    })
    .emits(PAIR)
    .observes(
        worth_relational::Observed::Aspect(MEETS),
        worth_relational::Reach::Settled,
    )
    .witnessed_rows();
    let input = DerivedDecl::tracked(MEETS, |_, _| {
        Ok(DerivedOutput::Inline(vec![Value::Int(42)]))
    });
    let home = opened(
        Schema::builder()
            .table(PART)
            .table(PAIR)
            .aspect(AspectDecl::field(OUTPUT, PART, FieldPolicy::Open))
            .aspect(AspectDecl::field(MEETS, PART, FieldPolicy::Open))
            .aspect(AspectDecl::field(GAP, PAIR, FieldPolicy::Open))
            .derived(path)
            .derived(input),
    );
    super::super::fixture::admit(&home, READER, OWNERS[0], &[Ability::Read]);
    home.act(MAIN, |tx| tx.create(PART, 4, OWNERS[0])).unwrap();
    let view = home.view(MAIN, READER, None).unwrap();
    let rows = view.entities(PAIR, None).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        view.get(rows[0], GAP)
            .unwrap()
            .unwrap()
            .field(0)
            .unwrap()
            .value(),
        Some(&Value::Int(42))
    );
    assert_eq!(attempts.load(Ordering::Relaxed), 1);
}

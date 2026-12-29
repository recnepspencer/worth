//! Wide schemas with sparse table IDs and many rows sharing a disclosure cluster.
use super::classes::Class;
use super::co_disclosure_world::{
    int, tables, CELL, CELLS, LOOSE, PEEK, POINTS, SHEET, TITLE, VALUE,
};
use super::fixture::unbounded_work;
use super::fixture::{clock, open, SCOPE};
use worth_authz::RebacPolicy;
use worth_id::TableId;
use worth_relational::{DerivedDecl, DerivedOutput, IndexDecl, IndexQuery, Schema, MAIN};
use worth_store::RamDisk;
use worth_value::Value;

fn wide_schema() -> Schema {
    let mut builder = CELLS.declare(tables());
    let mut policy = CELLS.inherited(RebacPolicy::new());
    for via in 100..170 {
        let class = Class {
            child: TableId::new(via * 1000),
            owner: SHEET,
            via,
        };
        builder = class.declare(builder.table(class.child));
        policy = class.inherited(policy);
    }
    builder
        .policy(policy)
        .index(IndexDecl::Interval {
            aspect: VALUE,
            low: 0,
            high: 0,
        })
        .partition_index(VALUE, POINTS)
        .derived(
            DerivedDecl::tracked(PEEK, |reads, cell| {
                let owner = reads.follow(cell, POINTS, 0)?.unwrap();
                let title = reads.get(owner, TITLE)?.unwrap();
                let value = reads.get(cell, VALUE)?.unwrap();
                let [Value::Int(offset), Value::Int(n)] = [&title[0], &value[0]] else {
                    panic!()
                };
                let hits = reads.probe_owned(owner, VALUE, IndexQuery::Stab(Value::Int(*n)))?;
                Ok(DerivedOutput::Inline(int(offset + n + hits.len() as i64)))
            })
            .reads_authored_indexes(),
        )
        .build()
        .unwrap()
}

#[test]
fn loose_rows_share_the_cluster_exclusion_check_on_a_cold_head() {
    let (disk, clock, schema) = (RamDisk::new(), clock(), wide_schema());
    let home = open(&disk, schema.clone(), &clock);
    home.act(MAIN, |tx| {
        for _ in 0..1024 {
            tx.create(LOOSE, 9, SCOPE)?;
        }
        Ok(())
    })
    .unwrap();
    home.checkpoint().unwrap();
    home.close().unwrap();
    drop(home);
    let home = open(&disk, schema, &clock);
    let mut tx = home.begin(MAIN, None).unwrap();
    for _ in 0..4096 {
        tx.create(LOOSE, 9, SCOPE).unwrap();
    }
    let before = home.tree_loads().unwrap();
    tx.check(&unbounded_work()).unwrap();
    let loads = home.tree_loads().unwrap() - before;
    // Allow ample room for changes in page layout while ruling out a
    // separate pair of boundary walks per sparse table per new row.
    assert!(loads < 100_000, "{loads} page loads");
}

#[test]
fn a_batch_of_dependents_recovers_and_follows_the_owner_after_a_crash() {
    let (disk, clock, schema) = (RamDisk::new(), clock(), wide_schema());
    let home = open(&disk, schema.clone(), &clock);
    let owner = CELLS.owner_of(1);
    home.act(MAIN, |tx| {
        tx.insert(owner, 1, SCOPE)?;
        tx.put(owner, TITLE, int(7))
    })
    .unwrap();
    home.checkpoint().unwrap();
    let mut tx = home.begin(MAIN, None).unwrap();
    let mut children = Vec::new();
    for n in 0..2048 {
        let cell = tx.create_child(CELL, owner).unwrap();
        tx.put(cell, POINTS, vec![Value::Entity(owner)]).unwrap();
        tx.put(cell, VALUE, int(n)).unwrap();
        children.push(cell);
    }
    let receipt = home.commit(tx).into_result().unwrap();
    assert_eq!(receipt.derived().evaluated, 2048);
    disk.crash();
    drop(home);
    let home = open(&disk, schema, &clock);
    let verify = |offset: i64| {
        let mut read = home.begin(MAIN, None).unwrap();
        for (n, &cell) in children.iter().enumerate() {
            assert_eq!(
                read.get(cell, PEEK).unwrap(),
                Some(int(offset + n as i64 + 1))
            );
        }
    };
    verify(7);
    let (_, receipt) = home.act(MAIN, |tx| tx.put(owner, TITLE, int(11))).unwrap();
    assert_eq!(receipt.derived().evaluated, 2048);
    verify(11);
}

#[test]
fn a_shared_point_or_the_last_probe_can_refuse_an_entire_batch() {
    use worth_relational::{ConflictReason, Error};

    let home = open(&RamDisk::new(), wide_schema(), &clock());
    let owner = CELLS.owner_of(1);
    let (cells, _) = home
        .act(MAIN, |tx| {
            tx.insert(owner, 1, SCOPE)?;
            tx.put(owner, TITLE, int(7))?;
            let mut cells = Vec::new();
            for n in 0..=64 {
                let cell = tx.create_child(CELL, owner)?;
                tx.put(cell, POINTS, vec![Value::Entity(owner)])?;
                tx.put(cell, VALUE, int(n))?;
                cells.push(cell);
            }
            Ok(cells)
        })
        .unwrap();
    let batch = || {
        let mut tx = home.begin(MAIN, None).unwrap();
        for (n, &cell) in cells.iter().take(64).enumerate() {
            tx.put(cell, VALUE, int(100 + n as i64)).unwrap();
        }
        tx
    };
    // Changing the owner also rewrites every existing output. Moving
    // a different cell into the last probe changes only its read set.
    for (entity, aspect, value, expected) in [
        (owner, TITLE, 11, ConflictReason::WriteWrite),
        (cells[64], VALUE, 163, ConflictReason::ReadSetChanged),
    ] {
        let stale = batch();
        home.act(MAIN, |tx| tx.put(entity, aspect, int(value)))
            .unwrap();
        let head = home.branch(MAIN).unwrap().head();
        let actual = home.commit(stale).into_result();
        assert!(
            matches!(
                actual,
                Err(Error::Conflict(reason)) if reason == expected
            ),
            "{value}: {actual:?}"
        );
        assert_eq!(home.branch(MAIN).unwrap().head(), head);
    }
    home.act(MAIN, |tx| tx.put(cells[64], VALUE, int(64)))
        .unwrap();
    let disjoint = batch();
    home.act(MAIN, |tx| tx.put(cells[64], VALUE, int(164)))
        .unwrap();
    home.commit(disjoint).into_result().unwrap();
    let mut read = home.begin(MAIN, None).unwrap();
    assert_eq!(read.get(cells[63], PEEK).unwrap(), Some(int(11 + 163 + 1)));
}

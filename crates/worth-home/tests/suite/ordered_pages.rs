//! Pages of an ordered index cost what they show, whatever the index holds,
//! and together list every visible row once in the index's order.

use std::cmp::Reverse;

use worth_authz::{Ability, FieldPolicy};
use worth_exec::{
    issue_root_work, unbounded_budget, uncancellable_token, ChargedBytes, ExecutionRequestPolicy,
};
use worth_home::Home;
use worth_id::{EntityId, SchemaAspectId, ScopeKey};
use worth_relational::{AspectDecl, IndexDecl, OrderedScan, Schema, MAIN};
use worth_store::RamDisk;
use worth_value::{KeyRange, Value};

use super::fixture::{admit, clock, open, principal, NODE, SCOPE};

/// `[rank: Int]`, open, under an ordered index.
const RANK: SchemaAspectId = SchemaAspectId::new(1);
const HIDDEN: ScopeKey = ScopeKey::__from_raw_storage(2);
const READER: EntityId = principal(3);

/// `rows` visible nodes, four to a rank, and a hidden one at every rank.
fn ranked(rows: i64) -> (Home, Vec<(i64, EntityId)>) {
    let schema = Schema::builder()
        .table(NODE)
        .aspect(AspectDecl::field(RANK, NODE, FieldPolicy::Open))
        .index(IndexDecl::Ordered {
            aspect: RANK,
            field: 0,
        })
        .build()
        .unwrap();
    let home = open(&RamDisk::new(), schema, &clock());
    admit(&home, READER, SCOPE, &[Ability::Read]);
    let shown = home.act(MAIN, |tx| {
        let mut shown = Vec::new();
        for at in 0..rows {
            let rank = at / 4;
            let node = tx.create(NODE, 0, SCOPE)?;
            tx.put(node, RANK, vec![Value::Int(rank)])?;
            shown.push((rank, node));
            if at % 4 == 0 {
                let hidden = tx.create(NODE, 0, HIDDEN)?;
                tx.put(hidden, RANK, vec![Value::Int(rank)])?;
            }
        }
        Ok(shown)
    });
    (home, shown.unwrap().0)
}

/// Every page of `limit` rows over `ranges`, and the rows each disclosed.
fn pages(
    home: &Home,
    ranges: &[KeyRange],
    reverse: bool,
    limit: usize,
) -> (Vec<EntityId>, Vec<u64>) {
    let (mut listed, mut disclosed) = (Vec::new(), Vec::new());
    let mut after = None;
    loop {
        let view = home.view(MAIN, READER, None).unwrap();
        let work = issue_root_work(
            ExecutionRequestPolicy::Serial,
            unbounded_budget(),
            uncancellable_token(),
        );
        let scan = OrderedScan {
            index: RANK,
            ranges,
            reverse,
            after,
            limit: Some(limit),
            aspects: &[RANK],
            bytes: ChargedBytes::new(8),
        };
        let page = view.scan_ordered(&scan, &work).unwrap().unwrap();
        after = page.next().cloned();
        let rows = page.into_rows();
        assert_eq!(work.ledger().work_units(), rows.len() as u64);
        listed.extend(rows.iter().map(|(row, _)| row.entity()));
        disclosed.push(view.rows_disclosed());
        if after.is_none() {
            return (listed, disclosed);
        }
    }
}

#[test]
fn ten_thousand_rows_page_twenty_at_a_time_disclosing_only_what_each_page_shows() {
    let (home, mut shown) = ranked(10_000);
    shown.sort();
    let (listed, disclosed) = pages(
        &home,
        &[KeyRange::of(&(Value::Int(0)..)).unwrap()],
        false,
        20,
    );
    assert_eq!(disclosed[0], 20);
    assert!(disclosed.iter().all(|rows| *rows <= 20));
    let expected: Vec<_> = shown.iter().map(|(_, node)| *node).collect();
    assert_eq!(listed, expected, "every row once, in order");
}

#[test]
fn a_reversed_page_walks_its_ranges_from_the_greatest_and_keeps_ties_in_entity_order() {
    let (home, mut shown) = ranked(120);
    shown.sort_by_key(|(rank, node)| (Reverse(*rank), *node));
    let ranges = [
        KeyRange::of(&(Value::Int(2)..=Value::Int(5))).unwrap(),
        KeyRange::of(&(Value::Int(11)..=Value::Int(20))).unwrap(),
    ];
    let expected: Vec<_> = (shown.iter())
        .filter(|(rank, _)| (2..=5).contains(rank) || (11..=20).contains(rank))
        .map(|(_, node)| *node)
        .collect();
    for limit in [1, 3, 4, 7, 100] {
        let (listed, _) = pages(&home, &ranges, true, limit);
        assert_eq!(listed, expected, "pages of {limit}");
    }
}

#[test]
fn an_open_pick_with_a_hidden_supplier_cannot_order_a_page_or_spend_work() {
    use super::fixture::{unbounded_work, OTHER};
    const LINK: SchemaAspectId = SchemaAspectId::new(2);
    const PICK: SchemaAspectId = SchemaAspectId::new(3);
    let schema = Schema::builder()
        .table(NODE)
        .table(OTHER)
        .aspect(AspectDecl::field(RANK, NODE, FieldPolicy::Open))
        .aspect(AspectDecl::field(LINK, NODE, FieldPolicy::Open))
        .aspect(AspectDecl::field(PICK, NODE, FieldPolicy::Open))
        .pick_within(PICK, RANK, LINK)
        .index(IndexDecl::Ordered {
            aspect: RANK,
            field: 0,
        })
        .index(IndexDecl::Ordered {
            aspect: PICK,
            field: 0,
        })
        .build()
        .unwrap();
    let home = open(&RamDisk::new(), schema, &clock());
    admit(&home, READER, SCOPE, &[Ability::Read]);
    home.act(MAIN, |tx| {
        let supplier = tx.create(OTHER, 0, HIDDEN)?;
        let usage = tx.create(NODE, 0, SCOPE)?;
        tx.put(usage, LINK, vec![Value::Entity(supplier)])?;
        tx.put(usage, RANK, vec![Value::UInt(2)])?;
        tx.put(
            usage,
            PICK,
            vec![Value::name(worth_value::PersistentNameId::from_bytes(
                [7; 32],
            ))],
        )
    })
    .unwrap();
    let view = home.view(MAIN, READER, None).unwrap();
    for (index, low) in [
        (RANK, Value::UInt(0)),
        (
            PICK,
            Value::name(worth_value::PersistentNameId::from_bytes([0; 32])),
        ),
    ] {
        let work = unbounded_work();
        let scan = OrderedScan {
            index,
            ranges: &[KeyRange::of(&(low..)).unwrap()],
            reverse: false,
            after: None,
            limit: Some(1),
            aspects: &[index],
            bytes: ChargedBytes::new(8),
        };
        assert!(view.scan_ordered(&scan, &work).unwrap().is_none());
        assert_eq!(work.ledger().work_units(), 0);
        assert_eq!(view.rows_disclosed(), 0);
    }
}

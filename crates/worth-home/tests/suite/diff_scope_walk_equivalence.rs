//! Incremental `diff_scope` BFS equivalence against full-scan disclosure across
//! inheritance diamonds and multi-hop predicate path rules.

use worth_authz::{
    Ability, Comparison, FieldPolicy, FieldRef, Grant, GrantTarget, Hop, HopPredicate, PathRule,
    RebacPolicy, RelationKind, Rights,
};
use worth_home::Home;
use worth_id::{EntityId, ScopeKey, TableId};
use worth_relational::{cluster_of, AspectDecl, Error, RelationDecl, Schema, MAIN};
use worth_store::{RamDisk, RamMedia};
use worth_value::Value;

use super::fixture::{clock, config, lifecycle, principal, LINK, NODE, OWNS, SCORE};

const SCOPE_A: ScopeKey = ScopeKey::__from_raw_storage(1);

#[test]
fn diff_scope_matches_full_scan_across_inheritance_and_multi_hop_paths() {
    let policy = RebacPolicy::new()
        .inherit_through(RelationKind::new(OWNS))
        .path(
            PathRule::allow(Rights::of(&[Ability::Read]))
                .hop(Hop::out(RelationKind::new(LINK)).when(HopPredicate::new(
                    FieldRef::new(SCORE, 0),
                    Comparison::Eq,
                    Value::Int(7),
                )))
                .hop(Hop::back(RelationKind::new(OWNS))),
        );
    let schema = Schema::builder()
        .table(NODE)
        .principals(NODE)
        .aspect(AspectDecl::field(SCORE, NODE, FieldPolicy::Open))
        .relation(RelationDecl::new(OWNS, NODE, NODE))
        .relation(RelationDecl::new(LINK, NODE, NODE))
        .policy(policy)
        .build()
        .unwrap();
    let disk = RamDisk::new();
    let home = Home::open(RamMedia::new(&disk), schema, config(&clock()))
        .unwrap()
        .0;
    let (reader, root_a, mid_1, mid_2, leaf, hub, bystander) = home
        .act(MAIN, |tx| {
            let mk = |tx: &mut worth_relational::Tx, score: i64| -> Result<EntityId, Error> {
                let id = tx.create(NODE, cluster_of(SCOPE_A), SCOPE_A)?;
                tx.put(id, SCORE, vec![Value::Int(score)])?;
                Ok(id)
            };
            let reader = mk(tx, 1)?;
            tx.set_principal(reader, true)?;
            lifecycle(tx, reader, MAIN)?;
            let (root_a, mid_1, mid_2, leaf) = (mk(tx, 1)?, mk(tx, 1)?, mk(tx, 1)?, mk(tx, 1)?);
            let (hub, bystander) = (mk(tx, 0)?, mk(tx, 0)?);
            tx.relate(OWNS, leaf, mid_1)?;
            tx.relate(OWNS, mid_1, root_a)?;
            tx.relate(OWNS, mid_2, root_a)?;
            tx.relate(LINK, bystander, hub)?;
            tx.relate(OWNS, reader, hub)?;
            tx.grant(&Grant::allow(
                EntityId::new(TableId::new(93), 1, 0),
                reader,
                Rights::of(&[Ability::Read]),
                GrantTarget::Entity(root_a),
            ))?;
            Ok((reader, root_a, mid_1, mid_2, leaf, hub, bystander))
        })
        .unwrap()
        .0;

    let v0 = home.view(MAIN, reader, None).unwrap();
    home.act(MAIN, |tx| {
        tx.put(hub, SCORE, vec![Value::Int(7)])?;
        tx.unrelate(OWNS, leaf, mid_1)?;
        tx.relate(OWNS, leaf, mid_2)?;
        tx.unrelate(OWNS, mid_1, root_a)?;
        Ok(())
    })
    .unwrap();
    let v1_inc = home.view(MAIN, reader, None).unwrap();

    // Touch an unrelated home authority row to force full-scan diff with identical disclosure.
    home.act(MAIN, |tx| {
        tx.set_principal(principal(88), true)?;
        tx.grant(&Grant::allow(
            EntityId::new(TableId::new(93), 2, 0),
            reader,
            Rights::of(&[Ability::Read]),
            GrantTarget::Entity(root_a),
        ))
    })
    .unwrap();
    let v1_full = home.view(MAIN, reader, None).unwrap();

    let (inc_rows, full_rows) = (
        v1_inc.diff_from(&v0).unwrap(),
        v1_full.diff_from(&v0).unwrap(),
    );
    assert_eq!(
        inc_rows, full_rows,
        "incremental BFS row diff must match full-scan"
    );
    assert!(inc_rows
        .iter()
        .any(|d| d.entity == bystander && d.after.is_some()));
    assert!(inc_rows
        .iter()
        .any(|d| d.entity == mid_1 && d.after.is_none()));
    assert!(!inc_rows.iter().any(|d| d.entity == leaf));
    assert_eq!(
        v1_inc.edge_diff_from(&v0).unwrap(),
        v1_full.edge_diff_from(&v0).unwrap(),
        "incremental BFS edge diff must match full-scan"
    );
}

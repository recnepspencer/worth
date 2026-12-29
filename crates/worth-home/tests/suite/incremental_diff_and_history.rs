//! Adversarial correctness, S8 non-interference, and history/undo preservation
//! tests for incremental disclosure-impact diffing (`diff_scope`) and
//! deduplicated `CommitWrite` checkpoints.

use worth_authz::{
    Ability, Comparison, FieldRef, Grant, GrantTarget, Hop, HopPredicate, PathRule, RebacPolicy,
    RelationKind, Rights,
};
use worth_home::Home;
use worth_id::{EntityId, TableId};
use worth_relational::{EdgeChangeKind, MAIN};
use worth_store::RamDisk;
use worth_value::Value;

use super::fixture::{
    admit, clock, home, label, lifecycle, open, principal, schema, schema_under, text, LABEL, LINK,
    NODE, OWNS, SCOPE, SCORE,
};

fn grant_entity_read(home: &Home, slot: u64, who: EntityId, entity: EntityId) {
    let grant = EntityId::new(TableId::new(93), slot, 0);
    home.act(MAIN, |tx| {
        tx.set_principal(who, true)?;
        lifecycle(tx, who, MAIN)?;
        tx.grant(&Grant::allow(
            grant,
            who,
            Rights::of(&[Ability::Read]),
            GrantTarget::Entity(entity),
        ))
    })
    .unwrap();
}

#[test]
fn incremental_diff_tracks_inherit_through_edge_addition_and_removal() {
    let home = home();
    let reader = principal(50);

    let (owner, child, grand) = home
        .act(MAIN, |tx| {
            let owner = label(tx, "owner", 1);
            let child = label(tx, "child", 2);
            let grand = label(tx, "grand", 3);
            tx.relate(OWNS, grand, child)?;
            tx.relate(LINK, child, grand)?;
            Ok((owner, child, grand))
        })
        .unwrap()
        .0;

    grant_entity_read(&home, 1, reader, owner);
    let v0 = home.view(MAIN, reader, None).unwrap();
    assert!(v0.get(child, LABEL).unwrap().is_none());
    assert!(v0.get(grand, LABEL).unwrap().is_none());

    // Connecting child -> owner via OWNS discloses both child and grand + their LINK edge.
    home.act(MAIN, |tx| tx.relate(OWNS, child, owner)).unwrap();
    let v1 = home.view(MAIN, reader, None).unwrap();

    let rows_added = v1.diff_from(&v0).unwrap();
    assert!(
        rows_added.iter().any(|r| r.entity == child),
        "child newly disclosed by OWNS edge must appear in diff_from"
    );
    assert!(
        rows_added.iter().any(|r| r.entity == grand),
        "transitive grandchild disclosed by OWNS chain must appear in diff_from"
    );
    let edges_added = v1.edge_diff_from(&v0).unwrap();
    assert!(
        edges_added.iter().any(|e| {
            e.change == EdgeChangeKind::Added
                && e.kind == LINK
                && ((e.from == child && e.to == grand) || (e.from == grand && e.to == child))
        }),
        "existing LINK edge between newly disclosed child and grand must appear in edge_diff_from"
    );

    // Removing child -> owner hides child and grand again.
    home.act(MAIN, |tx| tx.unrelate(OWNS, child, owner))
        .unwrap();
    let v2 = home.view(MAIN, reader, None).unwrap();

    let rows_removed = v2.diff_from(&v1).unwrap();
    assert!(rows_removed.iter().any(|r| r.entity == child));
    assert!(rows_removed.iter().any(|r| r.entity == grand));
    let edges_removed = v2.edge_diff_from(&v1).unwrap();
    assert!(edges_removed.iter().any(|e| {
        e.change == EdgeChangeKind::Removed
            && e.kind == LINK
            && ((e.from == child && e.to == grand) || (e.from == grand && e.to == child))
    }));
}

#[test]
fn incremental_diff_tracks_conflict_and_multi_hop_path_predicate_changes() {
    let policy = RebacPolicy::new()
        .inherit_through(RelationKind::new(OWNS))
        .deny_on_relation(RelationKind::new(LINK), Rights::of(&[Ability::Read]))
        .path(
            PathRule::allow(Rights::of(&[Ability::Read]))
                .hop(Hop::out(RelationKind::new(OWNS)).when(HopPredicate::new(
                    FieldRef::new(SCORE, 0),
                    Comparison::Ge,
                    Value::Int(10),
                )))
                .hop(Hop::out(RelationKind::new(OWNS))),
        );
    let disk = RamDisk::new();
    let home = open(&disk, schema_under(policy), &clock());

    let (reader, mid, target) = home
        .act(MAIN, |tx| {
            let reader = label(tx, "carol", 0);
            let mid = label(tx, "mid", 0);
            let target = label(tx, "secret", 1);
            tx.put(mid, SCORE, vec![Value::Int(1)])?;
            tx.relate(OWNS, target, mid)?;
            tx.relate(OWNS, mid, reader)?;
            Ok((reader, mid, target))
        })
        .unwrap()
        .0;
    admit(&home, reader, SCOPE, &[]);

    let v0 = home.view(MAIN, reader, None).unwrap();
    assert!(v0.get(target, LABEL).unwrap().is_none());

    // Raising mid's SCORE from 1 -> 20 satisfies the PathRule hop predicate -> discloses target!
    home.act(MAIN, |tx| tx.put(mid, SCORE, vec![Value::Int(20)]))
        .unwrap();
    let v1 = home.view(MAIN, reader, None).unwrap();
    assert!(v1.get(target, LABEL).unwrap().is_some());
    let diff1 = v1.diff_from(&v0).unwrap();
    assert!(
        diff1.iter().any(|r| r.entity == target),
        "target disclosed by hop predicate update must appear in diff_from"
    );

    // Adding a conflict edge (LINK) between target and reader denies Read -> hides target!
    home.act(MAIN, |tx| tx.relate(LINK, target, reader))
        .unwrap();
    let v2 = home.view(MAIN, reader, None).unwrap();
    assert!(v2.get(target, LABEL).unwrap().is_none());
    let diff2 = v2.diff_from(&v1).unwrap();
    assert!(
        diff2.iter().any(|r| r.entity == target),
        "target hidden by conflict edge must appear in diff_from"
    );
}

#[test]
fn s8_twin_world_hidden_relation_churn_produces_identical_diff_outputs() {
    let run_world = |with_hidden_churn: bool| {
        let disk = RamDisk::new();
        let home = open(&disk, schema(), &clock());
        let reader = principal(51);

        let (vis_a, vis_b) = home
            .act(MAIN, |tx| {
                let a = label(tx, "a", 1);
                let b = label(tx, "b", 2);
                tx.relate(OWNS, b, a)?;
                Ok((a, b))
            })
            .unwrap()
            .0;
        grant_entity_read(&home, 2, reader, vis_a);

        let before = home.view(MAIN, reader, None).unwrap();

        // Visible commit + optional hidden OWNS/LINK churn advancing relation_epoch.
        home.act(MAIN, |tx| {
            tx.put(vis_b, SCORE, vec![Value::Int(99)])?;
            tx.relate(LINK, vis_a, vis_b)?;
            if with_hidden_churn {
                let h1 = label(tx, "hidden1", 7);
                let h2 = label(tx, "hidden2", 8);
                tx.relate(OWNS, h2, h1)?;
                tx.relate(LINK, h1, h2)?;
            }
            Ok(())
        })
        .unwrap();

        let after = home.view(MAIN, reader, None).unwrap();
        let rows: Vec<_> = after
            .diff_from(&before)
            .unwrap()
            .into_iter()
            .map(|r| {
                (
                    r.entity,
                    r.aspect,
                    r.before.map(|b| b.fields().to_vec()),
                    r.after.map(|a| a.fields().to_vec()),
                )
            })
            .collect();
        let edges: Vec<_> = after
            .edge_diff_from(&before)
            .unwrap()
            .into_iter()
            .map(|e| (e.change, e.kind, e.from, e.to))
            .collect();
        (rows, edges)
    };

    let clean = run_world(false);
    let churned = run_world(true);
    assert_eq!(
        clean, churned,
        "S8 twin-world violation: hidden edges leaked into diff"
    );
    assert_eq!(clean.0.len(), 1);
    assert!(!clean.1.is_empty());
}

#[test]
fn history_views_and_undo_redo_preserve_inline_payloads_across_checkpoints() {
    let (disk, time) = (RamDisk::new(), clock());
    let home = open(&disk, schema(), &time);
    let reader = principal(52);
    admit(&home, reader, SCOPE, &[Ability::Read, Ability::Write]);

    let mut commits = Vec::new();
    let mut entities = Vec::new();
    for round in 1..=5i64 {
        let prev = entities.last().copied();
        let (e, receipt) = home
            .act(MAIN, |tx| {
                let e = tx.create(NODE, 0, SCOPE)?;
                tx.put(
                    e,
                    LABEL,
                    vec![text(&format!("payload-{round}")), Value::Int(round * 10)],
                )?;
                if let Some(p) = prev {
                    tx.put(p, SCORE, vec![Value::Int(round * 10)])?;
                }
                Ok(e)
            })
            .unwrap();
        commits.push(receipt.commit().unwrap());
        entities.push(e);
        home.checkpoint().unwrap();
    }
    home.close().unwrap();
    drop(home);

    // Cold reopen: every historical commit and diff reads back intact despite CommitWrite dedup.
    let home = open(&disk, schema(), &time);
    for (idx, &cid) in commits.iter().enumerate() {
        let view = home.view(MAIN, reader, Some(cid)).unwrap();
        let expected_name = format!("payload-{}", idx + 1);
        let row = view.get(entities[idx], LABEL).unwrap().unwrap();
        assert_eq!(row.fields()[0].value(), Some(&text(&expected_name)));
        if idx > 0 {
            let prev_view = home.view(MAIN, reader, Some(commits[idx - 1])).unwrap();
            let diff = view.diff_from(&prev_view).unwrap();
            assert!(diff.iter().any(|r| r.entity == entities[idx]));
        }
    }

    // Undo back 3 commits -> checkpoint -> reopen -> redo back up -> payloads 100% intact.
    for _ in 0..3 {
        home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
    }
    home.checkpoint().unwrap();
    let undone = home.view(MAIN, reader, None).unwrap();
    assert!(undone.get(entities[1], LABEL).unwrap().is_some());
    assert!(undone.get(entities[4], LABEL).unwrap().is_none());

    for _ in 0..3 {
        home.expected_head(MAIN)
            .and_then(|head| home.redo(&head, &head, None))
            .unwrap();
    }
    home.checkpoint().unwrap();
    let redone = home.view(MAIN, reader, None).unwrap();
    let restored = redone.get(entities[4], LABEL).unwrap().unwrap();
    assert_eq!(restored.fields()[0].value(), Some(&text("payload-5")));
}

#[test]
fn hidden_inheritance_traversal_exhaustion_is_twin_world_identical_on_diff() {
    let private_scope = worth_id::ScopeKey::named("private-traversal-scope");
    let run_world = |attach_to_a: bool| -> (bool, bool) {
        let policy = RebacPolicy::new()
            .inherit_through(RelationKind::new(OWNS))
            .deny_on_relation(RelationKind::new(LINK), Rights::of(&[Ability::Read]))
            .with_traversal_budget(2);
        let time = clock();
        let disk = RamDisk::new();
        let home = open(&disk, schema_under(policy), &time);
        let reader = principal(77);
        admit(&home, reader, SCOPE, &[Ability::Read]);

        // Private chain A -> B -> C (exceeds traversal budget 2) plus private X, Y.
        let ((a, x, y), _) = home
            .act(MAIN, |tx| {
                let a = tx.create(NODE, 1, private_scope)?;
                let b = tx.create(NODE, 1, private_scope)?;
                let c = tx.create(NODE, 1, private_scope)?;
                let x = tx.create(NODE, 1, private_scope)?;
                let y = tx.create(NODE, 1, private_scope)?;
                tx.relate(OWNS, a, b)?;
                tx.relate(OWNS, b, c)?;
                Ok((a, x, y))
            })
            .unwrap();

        let before = home.view(MAIN, reader, None).unwrap();
        home.act(MAIN, |tx| {
            tx.relate(LINK, if attach_to_a { a } else { x }, y)
        })
        .unwrap();
        let after = home.view(MAIN, reader, None).unwrap();
        (
            after.diff_from(&before).is_err(),
            after.edge_diff_from(&before).is_err(),
        )
    };

    let world_a = run_world(false);
    let world_b = run_world(true);
    assert_eq!(world_a, world_b);
    assert_eq!(world_a, (true, true));
}

#[test]
fn schema_builder_rejects_reserved_record_reference_relation_without_policy_mention() {
    let err = worth_relational::Schema::builder()
        .table(NODE)
        .relation(worth_relational::RelationDecl::new(u32::MAX, NODE, NODE))
        .build()
        .err()
        .expect("reserved relation kind u32::MAX must be rejected");
    assert!(
        matches!(
            err,
            worth_relational::Error::Schema(
                "relation kind u32::MAX is reserved for record references"
            )
        ),
        "expected reserved RelationDecl rejection, got {err:?}"
    );
}

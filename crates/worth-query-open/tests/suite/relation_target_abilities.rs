//! A relation declared `target_ability` links a writer's own row to a row
//! it may only read and link: relating and unrelating need that ability on
//! the target, never write, while the target's fields stay out of the
//! writer's reach, and a target it may not read answers exactly as an
//! absent one. Deleting the target detaches sources its deleter may not
//! see, but an edge the deleter unrelates itself needs write on its source.
//! A home refuses to open on a policy inheriting grants through such a
//! relation, which would hand the target's audience rights on the source.

use worth_query_decl::{worth_program, Ability, BranchAuthorization, RebacPolicy, WorthRelation};
use worth_query_host::{Acted, GrantTarget, Run, SnapshotRead, MAIN};
use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia};
use worth_query_ops::OpsReadExt;

use super::fixture::shop::{
    catalogued, home, member, planning, relate, CatalogPart, Cites, Curate, Plan, Uses, CATALOG,
    LINK, WRITE,
};
use super::fixture::shop::{ApprovePo, PurchaseOrder, ShopAbility, WorkOrder};
use super::fixture::{clock, grant, text, HOME};

#[test]
fn a_link_holder_relates_and_unrelates_a_part_it_may_not_write() {
    let home = home();
    let (_, part) = catalogued(&home);
    let (planner, order) = planning(&home, &[Ability::Read, LINK]);
    relate::<Uses>(&planner, order, part).unwrap();
    assert!(planner.pin().unwrap().edge::<Uses>(order, part).unwrap());
    planner
        .act(Run::fresh(planner.principal(), Plan {}), |w, _| {
            w.unrelate::<Uses>(order, part)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert!(!planner.pin().unwrap().edge::<Uses>(order, part).unwrap());
    let edit = planner
        .act(Run::fresh(planner.principal(), Curate {}), |w, _| {
            w.set(part, CatalogPart::COST, 1)
        })
        .and_then(Acted::executed);
    assert!(
        matches!(edit, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
        "{edit:?}"
    );
    assert_eq!(
        planner.pin().unwrap().view(part).unwrap().name,
        text("m6 bolt")
    );
}

#[test]
fn a_reader_without_the_target_ability_may_not_link() {
    let home = home();
    let (_, part) = catalogued(&home);
    let (planner, order) = planning(&home, &[Ability::Read]);
    let head = planner.pin().unwrap().commit();
    let refused = relate::<Uses>(&planner, order, part);
    assert!(
        matches!(refused, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
        "{refused:?}"
    );
    assert_eq!(planner.pin().unwrap().commit(), head, "nothing landed");
}

#[test]
fn a_link_without_read_answers_relate_as_for_an_absent_part() {
    let home = home();
    let (curator, part) = catalogued(&home);
    let (gone, _) = curator
        .act(Run::fresh(curator.principal(), Curate {}), |w, _| {
            let gone = w.in_scope(CATALOG).insert(CatalogPart {
                name: text("retired"),
                cost: 1,
            })?;
            Ok(gone)
        })
        .and_then(Acted::executed)
        .unwrap();
    curator
        .act(Run::fresh(curator.principal(), Curate {}), |w, _| {
            w.delete(gone)
        })
        .and_then(Acted::executed)
        .unwrap();
    let (planner, order) = planning(&home, &[LINK]);
    let pin = planner.pin().unwrap();
    assert!(
        matches!(pin.view(part), Err(ref e) if e.category() == worth_query_host::ErrorKind::NotFound)
    );
    assert!(pin.neighbors::<Uses>(order, 8).unwrap().steps().is_empty());
    let head = pin.commit();
    for (target, label) in [(part, "hidden"), (gone, "absent")] {
        let unlink = planner
            .act(Run::fresh(order, Plan {}), |w, _| {
                w.unrelate::<Uses>(order, target)
            })
            .and_then(Acted::executed)
            .map(drop);
        for refused in [relate::<Uses>(&planner, order, target), unlink] {
            assert!(
                matches!(refused, Err(ref __e) if __e.not_found() == Some(target.id())),
                "{label}: {refused:?}"
            );
        }
    }
    assert_eq!(planner.pin().unwrap().commit(), head, "nothing landed");
}

#[test]
fn deleting_a_linked_part_detaches_sources_its_deleter_may_not_see() {
    let home = home();
    let (curator, part) = catalogued(&home);
    let (planner, order) = planning(&home, &[Ability::Read, LINK]);
    relate::<Uses>(&planner, order, part).unwrap();
    let pin = curator.pin().unwrap();
    assert!(
        matches!(pin.view(order), Err(ref e) if e.category() == worth_query_host::ErrorKind::NotFound)
    );
    assert!(pin
        .neighbors_in::<Uses>(part, 8)
        .unwrap()
        .steps()
        .is_empty());
    curator
        .act(Run::fresh(curator.principal(), Curate {}), |w, _| {
            w.delete(part)
        })
        .and_then(Acted::executed)
        .unwrap();
    let after = planner.pin().unwrap();
    assert_eq!(after.view(order).unwrap().title, text("rebuild press"));
    assert!(after
        .neighbors::<Uses>(order, 8)
        .unwrap()
        .steps()
        .is_empty());
}

#[test]
fn an_edge_its_deleter_unrelates_itself_needs_write_on_the_source() {
    for detaching in [true, false] {
        let home = home();
        let (_, part) = catalogued(&home);
        let (planner, order) = planning(&home, &[Ability::Read, LINK]);
        let catalog = &[Ability::Read, Ability::Write, LINK];
        let reviewer = member(&home, "reviewer", (&[Ability::Read], catalog));
        match detaching {
            true => relate::<Uses>(&planner, order, part),
            false => relate::<Cites>(&planner, order, part),
        }
        .unwrap();
        let head = reviewer.pin().unwrap().commit();
        let refused = reviewer
            .act(Run::fresh(reviewer.principal(), Curate {}), |w, _| {
                match detaching {
                    true => w.unrelate::<Uses>(order, part)?,
                    false => w.unrelate::<Cites>(order, part)?,
                }
                w.delete(part)
            })
            .and_then(Acted::executed);
        assert!(
            matches!(refused, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
            "{refused:?}"
        );
        assert_eq!(reviewer.pin().unwrap().commit(), head, "nothing landed");
        let deleted = reviewer
            .act(Run::fresh(reviewer.principal(), Curate {}), |w, _| {
                w.delete(part)
            })
            .and_then(Acted::executed);
        // Deleting alone detaches the order, or is blocked by its citation.
        assert_eq!(deleted.is_ok(), detaching, "{deleted:?}");
        let pin = planner.pin().unwrap();
        assert_eq!(pin.view(order).unwrap().title, text("rebuild press"));
        let linked = match detaching {
            true => pin.neighbors::<Uses>(order, 8),
            false => pin.neighbors::<Cites>(order, 8),
        };
        assert_eq!(linked.unwrap().steps().len(), usize::from(!detaching));
    }
}

worth_program! {
    pub struct InheritingShop;
    name: "shop.inheriting",
    entities: [WorkOrder, CatalogPart, PurchaseOrder],
    relations: [Uses, Cites],
    actions: [Plan, Curate, ApprovePo],
    abilities: [ShopAbility],
    authorization: BranchAuthorization::all_from(
        RebacPolicy::new().inherit_through(Uses::RELATION.kind()),
    ),
}

#[test]
fn a_policy_inheriting_through_a_linking_relation_is_refused_at_open() {
    let config = HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]));
    let refused = worth_query_open::HomeBuilder::<InheritingShop>::new(
        RamMedia::new(&RamDisk::new()),
        config,
    )
    .open()
    .map(drop);
    assert!(
        matches!(
            refused,
            Err(ref __e) if __e.code() == "HOST_UNSUPPORTED"
        ),
        "{refused:?}"
    );
}

#[test]
fn target_ability_applies_to_fast_forward_and_three_way_merge() {
    for diverge in [false, true] {
        let home = home();
        let (_, part) = catalogued(&home);
        let (planner, order) = planning(&home, &[Ability::Read, LINK]);
        let writer = member(&home, "writer", (WRITE, WRITE));
        for (label, session) in [("merge planner", &planner), ("merge writer", &writer)] {
            grant(
                &home,
                (label, session.principal()),
                &[Ability::Merge],
                GrantTarget::Branch(MAIN),
            );
        }
        let source = planner.branches().create("plan").unwrap();
        planner.branches().switch(source).unwrap();
        relate::<Uses>(&planner, order, part).unwrap();
        planner.branches().switch(MAIN).unwrap();
        if diverge {
            planner
                .act(Run::fresh(order, Plan {}), |w, _| {
                    w.set(order, WorkOrder::TITLE, text("urgent"))
                })
                .and_then(Acted::executed)
                .unwrap();
        }
        let head = planner.pin().unwrap().commit();
        let refused = writer.branches().merge_branch(source, None, None);
        assert!(
            matches!(refused, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
            "{refused:?}"
        );
        assert_eq!(planner.pin().unwrap().commit(), head);
        planner.branches().merge_branch(source, None, None).unwrap();
        assert!(planner.pin().unwrap().edge::<Uses>(order, part).unwrap());
    }
}

#[test]
fn target_ability_survives_adoption_rewind_and_replay() {
    let home = home();
    let (_, part) = catalogued(&home);
    let (planner, order) = planning(&home, &[Ability::Read, LINK]);
    let gesture = planner.begin_gesture().unwrap();
    gesture
        .act(Run::fresh(order, Plan {}), |w, _| {
            w.relate::<Uses>(order, part)
        })
        .and_then(Acted::executed)
        .unwrap();
    gesture.adopt(None).unwrap();
    let linked = || planner.pin().unwrap().edge::<Uses>(order, part).unwrap();
    assert!(linked());
    let added = planner.pin().unwrap().commit();
    planner
        .history()
        .undo(&planner.branch_head().unwrap())
        .unwrap();
    assert!(!linked());
    planner
        .history()
        .redo(&planner.branch_head().unwrap())
        .unwrap();
    assert!(linked());
    planner.branches().revert_commit(added).unwrap();
    assert!(!linked());
    planner.branches().cherry_pick(added).unwrap();
    assert!(linked());
}

#[test]
fn target_ability_does_not_cover_a_field_merged_with_the_link() {
    let home = home();
    let (curator, part) = catalogued(&home);
    let (planner, order) = planning(&home, &[Ability::Read, LINK]);
    grant(
        &home,
        ("merge", planner.principal()),
        &[Ability::Merge],
        GrantTarget::Branch(MAIN),
    );
    let branch = planner.branches().create("reprice").unwrap();
    planner.branches().switch(branch).unwrap();
    relate::<Uses>(&planner, order, part).unwrap();
    curator.branches().switch(branch).unwrap();
    curator
        .act(Run::fresh(part, Curate {}), |w, _| {
            w.set(part, CatalogPart::COST, 15)
        })
        .and_then(Acted::executed)
        .unwrap();
    planner.branches().switch(MAIN).unwrap();
    let head = planner.pin().unwrap().commit();
    let refused = planner.branches().merge_branch(branch, None, None);
    assert!(
        matches!(refused, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
        "{refused:?}"
    );
    assert_eq!(planner.pin().unwrap().commit(), head);
}

#[test]
fn target_ability_alone_cannot_adopt_a_link_after_read_is_revoked() {
    let home = home();
    let (_, part) = catalogued(&home);
    let (planner, order) = planning(&home, &[LINK]);
    let scope = GrantTarget::Scope(CATALOG);
    grant(
        &home,
        ("temporary read", planner.principal()),
        &[Ability::Read],
        scope,
    );
    let gesture = planner.begin_gesture().unwrap();
    gesture
        .act(Run::fresh(order, Plan {}), |w, _| {
            w.relate::<Uses>(order, part)
        })
        .and_then(Acted::executed)
        .unwrap();
    let head = planner.pin().unwrap().commit();
    home.govern(|tx| tx.revoke(scope, worth_query_host::grant_named(b"temporary read")))
        .unwrap();
    let refused = gesture.adopt(None);
    assert!(
        matches!(refused, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
        "{refused:?}"
    );
    assert_eq!(planner.pin().unwrap().commit(), head);
}

/// The parent already dropped the link, so adopting has nothing left to
/// remove. It is still the author's own unlink and needs the target ability.
#[test]
fn adopting_an_unlink_the_parent_also_made_still_needs_the_target_ability() {
    for revoked in [false, true] {
        let home = home();
        let (_, part) = catalogued(&home);
        let (planner, order) = planning(&home, &[Ability::Read]);
        let scope = GrantTarget::Scope(CATALOG);
        let label = ("temporary link", planner.principal());
        grant(&home, label, &[LINK], scope);
        relate::<Uses>(&planner, order, part).unwrap();
        let gesture = planner.begin_gesture().unwrap();
        gesture
            .act(Run::fresh(order, Plan {}), |w, _| {
                w.unrelate::<Uses>(order, part)
            })
            .and_then(Acted::executed)
            .unwrap();
        planner
            .act(Run::fresh(order, Plan {}), |w, _| {
                w.unrelate::<Uses>(order, part)
            })
            .and_then(Acted::executed)
            .unwrap();
        if revoked {
            let id = worth_query_host::grant_named(b"temporary link");
            home.govern(|tx| tx.revoke(scope, id)).unwrap();
        }
        let head = planner.pin().unwrap().commit();
        let adopted = gesture.adopt(None);
        if revoked {
            assert!(
                matches!(adopted, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
                "{adopted:?}"
            );
            assert_eq!(planner.pin().unwrap().commit(), head);
        } else {
            adopted.unwrap();
        }
    }
}

/// A link that went with the part both sides deleted is cleanup. Adopting
/// the deletion asks nothing of the order it detached from.
#[test]
fn adopting_a_deletion_the_parent_also_made_needs_no_write_on_detached_sources() {
    let home = home();
    let (curator, part) = catalogued(&home);
    let (planner, order) = planning(&home, &[Ability::Read, LINK]);
    let reviewer = member(&home, "reviewer", (&[Ability::Read], WRITE));
    relate::<Uses>(&planner, order, part).unwrap();
    let gesture = reviewer.begin_gesture().unwrap();
    gesture
        .act(Run::fresh(part, Curate {}), |w, _| w.delete(part))
        .and_then(Acted::executed)
        .unwrap();
    curator
        .act(Run::fresh(part, Curate {}), |w, _| w.delete(part))
        .and_then(Acted::executed)
        .unwrap();
    gesture.adopt(None).unwrap();
    assert!(!planner.pin().unwrap().edge::<Uses>(order, part).unwrap());
}

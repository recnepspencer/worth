//! A retired root can still have a recorded holder on one branch when
//! the other branch has consumed it. Authored links distinguish the two.
use super::*;

fn retired() -> (World, History) {
    let w = start_with(terminal(&RamDisk::new()), 1);
    let root = current(&w.s).remove(0);
    w.mode(0).unwrap();
    (w, root)
}

fn consume(w: &World) {
    for mode in [1, 2, 0] {
        w.mode(mode).unwrap();
    }
}

#[test]
fn a_merge_preserves_the_renewed_holder_and_its_authored_links() {
    for strict in [false, true] {
        let (w, original) = retired();
        let source = w.fork();
        consume(&w);
        w.mode(1).unwrap();
        let renewed = current(&w.s).remove(0);
        assert_ne!(renewed.name, original.name);
        assert_ne!(renewed.entity, original.entity);
        let id = renewed.entity;
        w.s.act::<Ship, _>(Run::Fresh, w.s.principal(), None, |d| {
            d.relate::<Note>(w.manifest, id)
        })
        .and_then(Acted::executed)
        .unwrap();
        if strict {
            w.reserve(id);
        }
        let b = w.s.branches();
        b.switch(MAIN).unwrap();
        w.price(72);
        let review = b.preview_merge(source, None).unwrap();
        assert!(!review.fast_forward());
        let choices = review.resolutions();
        let shown = review
            .with_candidate(&choices, |v| {
                Ok((
                    histories(v)?,
                    v.edge::<Note>(w.manifest, id)?,
                    v.edge::<Reserved>(w.manifest, id)?,
                ))
            })
            .unwrap();
        assert_eq!(shown, (vec![renewed], true, strict));
        b.merge_branch(source, Some(&choices), Some(review.digest()), None)
            .unwrap();
        let landed = w.s.pin().unwrap();
        assert_eq!(histories(&landed).unwrap(), shown.0);
        assert!(landed.edge::<Note>(w.manifest, id).unwrap());
        assert_eq!(landed.edge::<Reserved>(w.manifest, id).unwrap(), strict);
        assert_eq!(landed.row(w.manifest).unwrap().item, strict.then_some(id));
        assert_eq!(landed.row(id).unwrap().price, 72);
    }
}

#[test]
fn picking_only_the_recreation_restores_the_unconsumed_target_holder() {
    for earlier in [false, true] {
        let (w, mut original) = retired();
        if earlier {
            consume(&w);
            w.mode(1).unwrap();
            original = current(&w.s).remove(0);
            w.mode(0).unwrap();
        }
        w.fork();
        consume(&w);
        w.mode(1).unwrap();
        let pick = w.s.pin().unwrap().commit();
        assert_ne!(current(&w.s)[0].name, original.name);
        let b = w.s.branches();
        b.switch(MAIN).unwrap();
        b.cherry_pick(pick).unwrap();
        assert_eq!(current(&w.s), [original]);
    }
}

#[test]
fn a_source_cannot_reuse_the_holder_of_a_root_consumed_on_the_target() {
    let (w, original) = retired();
    let source = w.fork();
    w.mode(1).unwrap();
    assert_eq!(current(&w.s), [original]);
    let b = w.s.branches();
    b.switch(MAIN).unwrap();
    consume(&w);
    let before = w.s.pin().unwrap().commit();
    let preview = b.preview_merge(source, None).map(drop);
    let merge = b.merge_branch(source, None, None, None).map(drop);
    for result in [preview, merge] {
        assert!(
            matches!(
                result, Err(Error::Relational(ref cause))
                if matches!(**cause, worth_relational::Error::Naming("divergent emitted lineage"))
            ),
            "{result:?}"
        );
    }
    assert_eq!(w.s.pin().unwrap().commit(), before);
    assert!(current(&w.s).is_empty());
}

// The target can hold a shipment whole independently of the requested
// split. Every whole shipment restates its renewable birth.
fn held_whole() -> World {
    let home = Home::<Shipping>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce_terminal_rows::<Pack, Order>(0, |r, id, rows| {
            let mode = r.field(id, Order::MODE)?;
            let price = r.field(id, Order::PRICE)?;
            let package = |part| NewPackage { part, price };
            if mode == 2 && price < 80 {
                for index in 1_u64..=2 {
                    let slot = rows.put(PlanKey::number(index), package(index))?;
                    rows.name(
                        slot,
                        NamePlan::split::<Names, _>(
                            PlanKey::word("whole"),
                            Role::Side,
                            Side { index },
                        ),
                    )?;
                }
            } else if mode != 0 {
                let slot = rows.put(PlanKey::word("whole"), package(0))?;
                if price >= 90 {
                    let label = rows.put(PlanKey::word("label"), package(3))?;
                    rows.link::<Next>(slot.clone().into(), label.clone().into())?;
                    rows.name(label, NamePlan::birth::<Names>(&PlanKey::word("label")))?;
                }
                rows.name(
                    slot,
                    NamePlan::renewable_birth::<Names>(&PlanKey::word("shipment")),
                )?;
            }
            Ok(mode)
        })
        .produce::<Contents, Package>(|r, id| {
            Ok(r.field(id, Package::PART)?.to_be_bytes().to_vec())
        })
        .produce::<Total, Order>(|r, id| r.field(id, Order::MODE))
        .open()
        .unwrap()
        .0;
    start_with(home, 1)
}

fn merge_held(w: &World, source: worth_query_host::BranchId, expected: &[History]) {
    let b = w.s.branches();
    let review = b.preview_merge(source, None).unwrap();
    assert!(!review.fast_forward());
    let choices = review.resolutions();
    let shown = review.with_candidate(&choices, |v| histories(v)).unwrap();
    assert_eq!(shown, expected);
    b.merge_branch(source, Some(&choices), Some(review.digest()), None)
        .unwrap();
    assert_eq!(current(&w.s), shown);
}

#[test]
fn a_surviving_whole_keeps_its_birth_when_merged_inputs_suppress_the_split() {
    let w = held_whole();
    let original = current(&w.s);
    let source = w.fork();
    w.mode(2).unwrap();
    assert_eq!(current(&w.s).len(), 2);
    w.s.branches().switch(MAIN).unwrap();
    w.price(80);
    merge_held(&w, source, &original);
}

#[test]
fn an_unlanded_split_leaves_the_retired_root_restorable_across_edits() {
    let w = held_whole();
    let original = current(&w.s);
    w.mode(0).unwrap();
    let source = w.fork();
    w.mode(1).unwrap();
    w.mode(2).unwrap();
    assert_eq!(current(&w.s).len(), 2);
    w.s.branches().switch(MAIN).unwrap();
    w.price(80);
    assert!(current(&w.s).is_empty());
    merge_held(&w, source, &original);
    w.price(81);
    assert_eq!(current(&w.s), original);
    w.mode(0).unwrap();
    assert!(current(&w.s).is_empty());
    w.mode(1).unwrap();
    assert_eq!(current(&w.s), original);
}

#[test]
fn a_superseded_whole_leaves_before_its_replacement_takes_the_same_slot() {
    let w = held_whole();
    let original = current(&w.s);
    let source = w.fork();
    for mode in [2, 0, 1] {
        w.mode(mode).unwrap();
    }
    let renewed = current(&w.s);
    assert_ne!(original[0].entity, renewed[0].entity);
    assert_ne!(original[0].name, renewed[0].name);
    w.s.branches().switch(MAIN).unwrap();
    w.s.act::<Ship, _>(Run::Fresh, w.s.principal(), None, |d| {
        d.set(w.manifest, Manifest::REVISION, 1)
    })
    .and_then(Acted::executed)
    .unwrap();
    merge_held(&w, source, &renewed);
}

#[test]
fn links_join_an_ordinary_row_to_the_root_chosen_after_landing() {
    let w = held_whole();
    let original = current(&w.s).remove(0);
    w.mode(0).unwrap();
    let source = w.fork();
    w.mode(1).unwrap();
    w.mode(2).unwrap();
    let b = w.s.branches();
    b.switch(MAIN).unwrap();
    w.price(90);
    let review = b.preview_merge(source, None).unwrap();
    let choices = review.resolutions();
    let shown = review
        .with_candidate(&choices, |view| {
            let pair = histories(view)?;
            assert_eq!(pair.len(), 2);
            assert_eq!(pair[0], original);
            assert!(view.edge::<Next>(original.entity, pair[1].entity)?);
            Ok(pair)
        })
        .unwrap();
    b.merge_branch(source, Some(&choices), Some(review.digest()), None)
        .unwrap();
    let landed = w.s.pin().unwrap();
    let pair = histories(&landed).unwrap();
    assert_eq!(pair[0], original);
    assert_eq!(pair[1].name, shown[1].name);
    assert!(landed
        .edge::<Next>(original.entity, pair[1].entity)
        .unwrap());
    assert_eq!(landed.row(original.entity).unwrap().price, 90);
}

// The second commit restores the root slot alongside the live successors
// of its first occupant. Landing has to perform both commits in one pool.
fn live_successors(join: bool) -> World {
    let home = Home::<Shipping>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce_terminal_rows::<Pack, Order>(0, move |r, id, rows| {
            let mode = r.field(id, Order::MODE)?;
            let price = r.field(id, Order::PRICE)?;
            let package = |part| NewPackage { part, price };
            if matches!(mode, 1 | 3 | 5) {
                let key = if mode == 5 {
                    PlanKey::word("new")
                } else {
                    PlanKey::word("whole")
                };
                let whole = rows.put(key, package(0))?;
                rows.name(
                    whole,
                    NamePlan::renewable_birth::<Names>(&PlanKey::word("shipment")),
                )?;
            }
            if mode == 1 && join {
                let other = rows.put(PlanKey::word("other"), package(1))?;
                rows.name(other, NamePlan::birth::<Names>(&PlanKey::word("other")))?;
            } else if mode >= 2 && join {
                let joined = rows.put(PlanKey::word("joined"), package(2))?;
                rows.name(
                    joined,
                    NamePlan::merge(&[PlanKey::word("whole"), PlanKey::word("other")]),
                )?;
            } else if mode >= 2 {
                for index in 1_u64..=2 {
                    let slot = rows.put(PlanKey::number(index), package(index))?;
                    // Keep the parts while dropping the renewed root.
                    if mode == 4 {
                        continue;
                    }
                    rows.name(
                        slot,
                        NamePlan::split::<Names, _>(
                            PlanKey::word("whole"),
                            Role::Side,
                            Side { index },
                        ),
                    )?;
                }
            }
            Ok(mode)
        })
        .produce::<Contents, Package>(|r, id| {
            Ok(r.field(id, Package::PART)?.to_be_bytes().to_vec())
        })
        .produce::<Total, Order>(|r, id| r.field(id, Order::MODE))
        .open()
        .unwrap()
        .0;
    start_with(home, 1)
}

fn merge_beside_successors(join: bool) {
    let w = live_successors(join);
    let original = current(&w.s);
    let source = w.fork();
    w.mode(2).unwrap();
    let successors = current(&w.s);
    assert_eq!(successors.len(), if join { 1 } else { 2 });
    for next in &successors {
        assert_eq!(next.parents.len(), original.len());
        assert!(original.iter().all(|p| next.parents.contains(&p.name)));
    }
    w.mode(3).unwrap();
    let expected = current(&w.s);
    assert_eq!(expected[1..], successors);
    let renewed = &expected[0];
    assert_ne!(renewed.name, original[0].name);
    assert_ne!(renewed.entity, original[0].entity);
    w.s.act::<Ship, _>(Run::Fresh, w.s.principal(), None, |d| {
        d.relate::<Note>(w.manifest, renewed.entity)
    })
    .and_then(Acted::executed)
    .unwrap();
    let b = w.s.branches();
    b.switch(MAIN).unwrap();
    w.s.act::<Ship, _>(Run::Fresh, w.s.principal(), None, |d| {
        d.set(w.manifest, Manifest::REVISION, 1)
    })
    .and_then(Acted::executed)
    .unwrap();
    let review = b.preview_merge(source, None).unwrap();
    assert!(!review.fast_forward());
    let choices = review.resolutions();
    let shown = review
        .with_candidate(&choices, |v| {
            assert!(v.edge::<Note>(w.manifest, renewed.entity)?);
            histories(v)
        })
        .unwrap();
    assert_eq!(shown, expected);
    b.merge_branch(source, Some(&choices), Some(review.digest()), None)
        .unwrap();
    assert_eq!(current(&w.s), expected);
    assert!(w
        .s
        .pin()
        .unwrap()
        .edge::<Note>(w.manifest, renewed.entity)
        .unwrap());
}

#[test]
fn a_renewed_root_lands_beside_its_live_split_parts() {
    merge_beside_successors(false);
}

#[test]
fn a_renewed_root_lands_beside_the_live_result_of_a_merge() {
    merge_beside_successors(true);
}

#[test]
fn adopting_a_gesture_keeps_the_renewed_root_and_live_successors() {
    for join in [false, true] {
        let w = live_successors(join);
        let gesture = w.s.begin_gesture().unwrap();
        for mode in [2, 3] {
            gesture
                .act::<Ship, _>(Run::Fresh, gesture.principal(), None, |d| {
                    d.set(w.order, Order::MODE, mode)
                })
                .and_then(Acted::executed)
                .unwrap();
        }
        let expected = histories(&gesture.pin().unwrap()).unwrap();
        gesture.adopt().unwrap();
        assert_eq!(current(&w.s), expected);
    }
}

#[test]
fn a_reviewed_revert_restores_the_renewed_root_beside_its_live_parts() {
    let w = live_successors(false);
    w.mode(2).unwrap();
    w.mode(3).unwrap();
    let expected = current(&w.s);
    w.mode(4).unwrap();
    let b = w.s.branches();
    let review = b.review_revert(w.s.pin().unwrap().commit()).unwrap();
    let (shown, candidate) = review.inspect(|v| histories(v)).unwrap();
    assert_eq!(candidate, expected);
    b.land_revert(shown).unwrap();
    assert_eq!(current(&w.s), expected);
}

#[test]
fn a_disjoint_slot_can_renew_a_root_consumed_in_the_same_commit() {
    for join in [false, true] {
        let w = live_successors(join);
        let original = current(&w.s);
        w.mode(5).unwrap();
        let now = current(&w.s);
        assert_ne!(now[0].name, original[0].name);
        assert_ne!(now[0].entity, original[0].entity);
        assert_eq!(now.len(), if join { 2 } else { 3 });
        assert!(now[1..]
            .iter()
            .all(|p| p.parents.contains(&original[0].name)));
    }
}

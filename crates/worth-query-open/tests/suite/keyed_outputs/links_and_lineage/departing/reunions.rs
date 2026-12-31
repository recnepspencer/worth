//! A split and its reunion can both be on the source. The target still
//! holds the whole they began with, so its slots alone cannot show either.
use super::*;
use std::slice::from_ref;
use worth_query_ops::{OpsConflictReviewExt, OpsReadExt};

type Edges = (bool, bool);

fn edges(
    w: &World,
    v: &(impl SnapshotRead<Shipping> + OpsReadExt<Shipping>),
    id: EntityRef<Package>,
) -> Result<Edges, Error> {
    Ok((
        v.edge::<Note>(w.manifest, id)?,
        v.edge::<Reserved>(w.manifest, id)?,
    ))
}

fn note(w: &World, id: EntityRef<Package>) {
    w.s.act(Run::fresh(w.s.principal(), Ship {}), |d, _| {
        d.relate::<Note>(w.manifest, id)
    })
    .and_then(Acted::executed)
    .unwrap();
}

fn revise(w: &World, revision: u64) {
    w.s.act(Run::fresh(w.s.principal(), Ship {}), |d, _| {
        d.set(w.manifest, Manifest::REVISION, revision)
    })
    .and_then(Acted::executed)
    .unwrap();
}

fn link(w: &World, id: EntityRef<Package>, (weak, strict): Edges) {
    if weak {
        note(w, id);
    }
    if strict {
        w.reserve(id);
    }
}

/// Splits and reunites the one shipment, leaving its joined package.
fn reunite(w: &World, count: u64) -> History {
    w.mode(count).unwrap();
    assert_eq!(current(&w.s).len() as u64, count);
    w.mode(1).unwrap();
    let held = current(&w.s);
    assert_eq!((held.len(), held[0].parents.len() as u64), (1, count));
    held[0].clone()
}

/// Reviews and lands `source`, holding the landing to what was shown.
fn land(w: &World, source: worth_query_host::BranchId, linked: EntityRef<Package>) -> Edges {
    let b = w.s.branches();
    let review = b
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    assert!(!review.fast_forward());
    let shown = review
        .with_candidate(|v| Ok((histories(v)?, edges(w, v, linked)?)))
        .unwrap();
    b.ref_transaction().unwrap().land(review, None).unwrap();
    let pin = w.s.pin().unwrap();
    let landed = (histories(&pin).unwrap(), edges(w, &pin, linked).unwrap());
    assert_eq!(landed, shown);
    landed.1
}

#[test]
fn a_merge_carries_a_reunion_and_the_links_authored_on_it() {
    for links in [(false, false), (true, false), (true, true)] {
        for source_prices in [false, true] {
            let w = start_with(terminal(&RamDisk::new()), 1);
            let root = current(&w.s)[0].clone();
            let source = w.fork();
            let joined = reunite(&w, 2);
            assert_ne!(joined.entity, root.entity);
            link(&w, joined.entity, links);
            // Each side edits a field the other leaves alone.
            let edit = |priced| if priced { w.price(72) } else { revise(&w, 9) };
            edit(source_prices);
            assert_eq!(current(&w.s), from_ref(&joined));
            w.s.branches().switch(MAIN).unwrap();
            edit(!source_prices);
            assert_eq!(land(&w, source, joined.entity), links);
            assert_eq!(current(&w.s), from_ref(&joined));
            let pin = w.s.pin().unwrap();
            assert_eq!(pin.row(joined.entity).unwrap().price, 72);
            let manifest = pin.row(w.manifest).unwrap();
            assert_eq!(manifest.revision, 9);
            assert_eq!(manifest.item, links.1.then_some(joined.entity));
            assert_eq!(
                pin.resolve_name(root.name, NameSelection::Exact).unwrap(),
                ResolvedName::Exact(joined.entity.id())
            );
        }
    }
}

#[test]
fn adopting_a_gesture_keeps_the_piece_it_reunited() {
    let w = start_with(terminal(&RamDisk::new()), 1);
    let gesture = w.s.begin_gesture().unwrap();
    let act = |mode| {
        gesture
            .act(
                Run::fresh(gesture.pin().unwrap().principal(), Ship {}),
                |d, _| d.set(w.order, Order::MODE, mode),
            )
            .and_then(Acted::executed)
            .unwrap();
    };
    act(2);
    act(1);
    let joined = histories(&gesture.pin().unwrap()).unwrap();
    assert_eq!(joined[0].parents.len(), 2);
    gesture
        .act(
            Run::fresh(gesture.pin().unwrap().principal(), Ship {}),
            |d, _| d.relate::<Reserved>(w.manifest, joined[0].entity),
        )
        .and_then(Acted::executed)
        .unwrap();
    gesture.adopt(None).unwrap();
    assert_eq!(current(&w.s), joined);
    let pin = w.s.pin().unwrap();
    assert!(pin.edge::<Reserved>(w.manifest, joined[0].entity).unwrap());
}

#[test]
fn a_reunion_lands_where_the_target_never_held_the_root_or_retired_it() {
    for retired in [false, true] {
        let w = start_with(terminal(&RamDisk::new()), u64::from(retired));
        if retired {
            w.mode(0).unwrap();
        }
        let source = w.fork();
        w.mode(1).unwrap();
        let joined = reunite(&w, 3);
        link(&w, joined.entity, (true, true));
        w.s.branches().switch(MAIN).unwrap();
        w.price(72);
        assert_eq!(land(&w, source, joined.entity), (true, true));
        assert_eq!(current(&w.s), [joined]);
    }
}

#[test]
fn a_link_the_target_authored_follows_its_package_into_the_reunion() {
    for links in [(true, false), (false, true), (true, true)] {
        for source_links in [(false, false), (true, true)] {
            let w = start_with(terminal(&RamDisk::new()), 1);
            let root = current(&w.s)[0].clone();
            let source = w.fork();
            let joined = reunite(&w, 2);
            if source_links.0 {
                note(&w, joined.entity);
            }
            w.price(72);
            w.s.branches().switch(MAIN).unwrap();
            link(&w, root.entity, links);
            let weak = links.0 || source_links.0;
            assert_eq!(land(&w, source, joined.entity), (weak, links.1));
            assert_eq!(current(&w.s), [joined]);
            let pin = w.s.pin().unwrap();
            assert_eq!(edges(&w, &pin, root.entity).unwrap(), (false, false));
        }
    }
}

#[test]
fn a_reunion_on_the_target_outlives_an_edit_of_the_whole_it_consumed() {
    let w = start_with(terminal(&RamDisk::new()), 1);
    let source = w.fork();
    w.price(72);
    w.s.branches().switch(MAIN).unwrap();
    let joined = reunite(&w, 2);
    link(&w, joined.entity, (true, true));
    assert_eq!(land(&w, source, joined.entity), (true, true));
    assert_eq!(current(&w.s), from_ref(&joined));
    assert_eq!(w.s.pin().unwrap().row(joined.entity).unwrap().price, 72);
}

#[test]
fn picking_only_the_reunion_leaves_the_target_whole() {
    let w = start_with(terminal(&RamDisk::new()), 1);
    let root = current(&w.s);
    w.fork();
    reunite(&w, 2);
    let pick = w.s.pin().unwrap().commit();
    w.s.branches().switch(MAIN).unwrap();
    w.price(72);
    let before = w.s.pin().unwrap().commit();
    let picked = w.s.branches().cherry_pick(pick);
    assert!(picked.is_ok() || w.s.pin().unwrap().commit() == before);
    assert_eq!(current(&w.s), root);
}

#[test]
fn a_landed_reunion_reopens_cold_and_its_reviewed_revert_keeps_the_piece() {
    let disk = RamDisk::new();
    let w = start_with(terminal(&disk), 1);
    let source = w.fork();
    let joined = reunite(&w, 2);
    note(&w, joined.entity);
    w.s.branches().switch(MAIN).unwrap();
    w.price(72);
    assert_eq!(land(&w, source, joined.entity), (true, false));
    let (order, manifest, who) = (w.order, w.manifest, w.s.principal());
    worth_query_ops::OpsHome::new(&w.home).checkpoint().unwrap();
    drop(w);
    disk.crash();
    let calls = Arc::new(AtomicUsize::new(0));
    let home = counted(&disk, calls.clone());
    let s = home.session(who).unwrap();
    assert_eq!(current(&s), from_ref(&joined));
    assert!(s
        .pin()
        .unwrap()
        .edge::<Note>(manifest, joined.entity)
        .unwrap());
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    s.act(Run::fresh(who, Ship {}), |d, _| {
        d.set(order, Order::PRICE, 81)
    })
    .and_then(Acted::executed)
    .unwrap();
    let b = s.branches();
    let review = b
        .review(worth_query_host::ReviewTarget::Revert(
            s.pin().unwrap().commit(),
        ))
        .unwrap();
    let candidate = review
        .with_candidate(|v| Ok((histories(v)?, v.edge::<Note>(manifest, joined.entity)?)))
        .unwrap();
    assert_eq!(candidate, (vec![joined.clone()], true));
    let reviewed = calls.load(Ordering::Relaxed);
    review.commit(None, None).unwrap();
    assert_eq!(calls.load(Ordering::Relaxed), reviewed);
    let pin = s.pin().unwrap();
    assert_eq!(histories(&pin).unwrap(), from_ref(&joined));
    assert!(pin.edge::<Note>(manifest, joined.entity).unwrap());
    assert_eq!(pin.row(joined.entity).unwrap().price, 72);
}

#[test]
fn a_withheld_reunion_in_the_same_merge_is_not_observable() {
    let private = ScopeKey::named("private");
    let twin = |reunites| {
        let w = start_with(terminal(&RamDisk::new()), 1);
        let other = principal(&w.home, "other", OWNER);
        grant(
            &w.home,
            ("private", other),
            OWNER,
            GrantTarget::Scope(private),
        );
        let s = w.home.session(other).unwrap();
        let (hidden, _) = s
            .act(Run::fresh(other, Ship {}), |d, _| {
                d.in_scope(private);
                let account = d.insert(Account { code: 42 })?;
                d.insert(Order {
                    account,
                    mode: 1,
                    price: 999,
                })
            })
            .and_then(Acted::executed)
            .unwrap();
        let source = w.fork();
        s.branches().switch(source).unwrap();
        for mode in if reunites { [2, 1] } else { [1, 1] } {
            s.act(Run::fresh(other, Ship {}), |d, _| {
                d.set(hidden, Order::MODE, mode)
            })
            .and_then(Acted::executed)
            .unwrap();
        }
        let joined = reunite(&w, 2);
        link(&w, joined.entity, (true, true));
        w.s.branches().switch(MAIN).unwrap();
        w.price(72);
        // Only a reader of both scopes can merge what one of them withholds.
        let b = s.branches();
        b.switch(MAIN).unwrap();
        let review = b
            .review(worth_query_host::ReviewTarget::Merge(source))
            .unwrap();
        b.ref_transaction().unwrap().land(review, None).unwrap();
        let all = current(&s);
        assert_eq!(all.len(), 2);
        assert_eq!(all.iter().all(|p| p.parents.len() == 2), reunites);
        let landed = current(&w.s);
        assert_eq!(landed, [joined]);
        let links = edges(&w, &w.s.pin().unwrap(), landed[0].entity).unwrap();
        assert_eq!(links, (true, true));
        // Row ids are random in each world. The refusal may name only this one.
        let id = landed[0].entity.id().to_string();
        let refused = w.mode(0).unwrap_err().to_string();
        assert!(refused.contains(&id));
        let refused = refused.replace(&id, "package");
        (links, landed[0].name.id().to_bytes(), refused)
    };
    assert_eq!(twin(false), twin(true));
}

#[test]
fn a_shipment_the_target_withdrew_leaves_no_link_to_the_reunion() {
    for links in [(false, false), (true, false), (false, true)] {
        let w = start_with(terminal(&RamDisk::new()), 1);
        let source = w.fork();
        let joined = reunite(&w, 2);
        link(&w, joined.entity, links);
        w.s.branches().switch(MAIN).unwrap();
        w.mode(0).unwrap();
        let before = w.s.pin().unwrap().commit();
        if links.1 {
            // A required link cannot outlive its package.
            let b = w.s.branches();
            let shown = b
                .review(worth_query_host::ReviewTarget::Merge(source))
                .and_then(|review| review.with_candidate(|v| histories(v)));
            assert!(shown.is_err());
            assert!(b.merge_branch(source, None, None).is_err());
            assert_eq!(w.s.pin().unwrap().commit(), before);
        } else {
            assert_eq!(land(&w, source, joined.entity), (false, false));
        }
        assert!(current(&w.s).is_empty());
    }
}

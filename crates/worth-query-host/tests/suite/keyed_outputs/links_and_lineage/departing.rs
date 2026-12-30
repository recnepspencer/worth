//! The same order can be whole before or after a reunion. Its current
//! inputs alone cannot say which slot to keep or which name to consume.
mod derived_reunions;
mod kept_merges;
mod overlaps;
mod renewals;
mod restamped_inputs;
mod reunions;
mod suppressed;
use super::*;
use crate::suite::fixture::grant;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use worth_query_host::{EntityLineage, RevertSide, ScopeKey, SnapshotRead};

type History = EntityLineage<EntityRef<Package>>;

fn terminal(disk: &RamDisk) -> Home<Shipping> {
    counted(disk, Arc::default())
}

fn counted(disk: &RamDisk, calls: Arc<AtomicUsize>) -> Home<Shipping> {
    let (contents, total) = (calls.clone(), calls.clone());
    Home::<Shipping>::builder(RamMedia::new(disk), config())
        .produce_terminal_rows::<Pack, Order>(0, move |r, id, rows| {
            calls.fetch_add(1, Ordering::Relaxed);
            let count = r.field(id, Order::MODE)?;
            let price = r.field(id, Order::PRICE)?;
            let prior = r.departing::<Package>()?;
            if count == 99 {
                // Even catching an own-output refusal must fail settlement.
                let _ = r.name_of(prior[0].entity.id());
                return Ok(0);
            }
            let package = |part| NewPackage { part, price };
            for p in &prior {
                let history = p.lineage.as_ref().unwrap();
                assert_eq!(history.entity, p.entity);
                let part = p.field(Package::PART)?;
                if part > 0 {
                    assert_eq!(*p.key(), PlanKey::number(part));
                    assert_eq!(history.parents.len(), 1);
                } else if *p.key() == PlanKey::word("joined") {
                    assert!(history.parents.len() >= 2);
                } else {
                    assert_eq!(*p.key(), PlanKey::word("whole"));
                    assert!(history.parents.is_empty());
                }
            }
            match (count, prior.as_slice()) {
                (0, _) => {}
                (1, []) => {
                    let slot = rows.put(PlanKey::word("whole"), package(0))?;
                    rows.name(
                        slot,
                        NamePlan::renewable_birth::<Names>(&PlanKey::word("shipment")),
                    )?;
                }
                (1, [one]) => {
                    rows.put(*one.key(), package(0))?;
                }
                (1, parts) => {
                    let keys: Vec<_> = parts.iter().map(|p| *p.key()).collect();
                    let slot = rows.put(PlanKey::word("joined"), package(0))?;
                    rows.name(slot, NamePlan::merge(&keys))?;
                }
                (_, [one]) => {
                    for index in 1..=count {
                        let slot = rows.put(PlanKey::number(index), package(index))?;
                        rows.name(
                            slot,
                            NamePlan::split::<Names, _>(*one.key(), Role::Side, Side { index }),
                        )?;
                    }
                }
                (_, parts) if parts.len() as u64 == count => {
                    for p in parts {
                        rows.put(*p.key(), package(p.field(Package::PART)?))?;
                    }
                }
                _ => return Err(Unproduced::refused("split requires a whole shipment")),
            }
            Ok(prior
                .first()
                .map(|p| p.field(Package::PRICE))
                .transpose()?
                .unwrap_or_default())
        })
        .produce::<Contents, Package>(move |r, id| {
            contents.fetch_add(1, Ordering::Relaxed);
            Ok(r.field(id, Package::PART)?.to_be_bytes().to_vec())
        })
        .produce::<Total, Order>(move |r, id| {
            total.fetch_add(1, Ordering::Relaxed);
            r.field(id, Order::MODE)
        })
        .open()
        .unwrap()
        .0
}

fn histories(view: &impl SnapshotRead<Shipping>) -> Result<Vec<History>, Error> {
    view.query(Packages)?
        .rows()
        .iter()
        .map(|p| Ok(view.lineage_of(p.id().unwrap())?.unwrap()))
        .collect()
}

fn current(s: &Session<Shipping>) -> Vec<History> {
    histories(&s.pin().unwrap()).unwrap()
}

#[test]
fn a_reunion_survives_cold_edits_and_parents_the_next_split() {
    let disk = RamDisk::new();
    let w = start_with(terminal(&disk), 1);
    let root = current(&w.s)[0].name;
    w.mode(3).unwrap();
    let children = current(&w.s);
    assert_eq!(children.len(), 3);
    assert!(children.iter().all(|c| c.parents == [root]));
    w.mode(1).unwrap();
    let joined = current(&w.s);
    let mut names: Vec<_> = children.iter().map(|c| c.name).collect();
    names.sort();
    assert_eq!(joined[0].parents, names);
    let (order, who) = (w.order, w.s.principal());
    w.home.checkpoint().unwrap();
    drop(w);
    disk.crash();
    let calls = Arc::new(AtomicUsize::new(0));
    let home = counted(&disk, calls.clone());
    let s = home.session(who).unwrap();
    assert_eq!(current(&s), joined);
    assert_eq!(
        s.pin()
            .unwrap()
            .resolve_name(root, NameSelection::Exact)
            .unwrap(),
        ResolvedName::Exact(joined[0].entity.id())
    );
    let stats = || {
        home.diagnostics()
            .settlement_stats::<Pack>(None)
            .unwrap()
            .executions
    };
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    let baseline = stats();
    s.act::<Ship, _>(Run::Fresh, who, None, |d| d.set(order, Order::PRICE, 81))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(current(&s), joined);
    assert_eq!(
        s.pin().unwrap().produced::<Pack, _>(order).unwrap(),
        Some(50)
    );
    s.act::<Ship, _>(Run::Fresh, who, None, |d| d.set(order, Order::MODE, 2))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(stats() - baseline, 2);
    let parts = current(&s);
    assert_eq!(parts.len(), 2);
    assert!(parts.iter().all(|p| p.parents == [joined[0].name]));
    assert_eq!(
        s.pin().unwrap().produced::<Pack, _>(order).unwrap(),
        Some(81)
    );
    for mode in [0, 1] {
        s.act::<Ship, _>(Run::Fresh, who, None, |d| d.set(order, Order::MODE, mode))
            .and_then(Acted::executed)
            .unwrap();
    }
    let fresh = current(&s);
    assert_eq!(fresh.len(), 1);
    assert_ne!(fresh[0].name, root);
    assert!(fresh[0].parents.is_empty());
}

#[test]
fn consumed_roots_stay_retired_but_an_unconsumed_birth_restores() {
    let w = start_with(terminal(&RamDisk::new()), 1);
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..6 {
        let before = current(&w.s);
        assert!(seen.insert(before[0].name));
        w.mode(0).unwrap();
        w.mode(1).unwrap();
        assert_eq!(current(&w.s), before);
        w.mode(2).unwrap();
        w.mode(0).unwrap();
        assert!(current(&w.s).is_empty());
        w.mode(1).unwrap();
        assert!(matches!(
            w.s.pin()
                .unwrap()
                .resolve_name(before[0].name, NameSelection::Exact)
                .unwrap(),
            ResolvedName::Retired { .. }
        ));
    }
}

#[test]
fn reviewed_inverse_reunites_live_parts_or_recreates_after_retirement() {
    for retire in [false, true] {
        let w = start_with(terminal(&RamDisk::new()), 1);
        let root = current(&w.s)[0].name;
        w.mode(2).unwrap();
        let split = w.s.pin().unwrap().commit();
        if retire {
            w.mode(0).unwrap();
        }
        let b = w.s.branches();
        let mut review = b.review_revert(split).unwrap();
        if let [field] = review.field_conflicts() {
            review = review.choose(field, RevertSide::RestoreBefore).unwrap();
        }
        let (shown, candidate) = review.inspect(|view| histories(view)).unwrap();
        assert_eq!(candidate.len(), 1);
        assert_ne!(candidate[0].name, root);
        assert_eq!(candidate[0].parents.len(), if retire { 0 } else { 2 });
        b.land_revert(shown).unwrap();
        assert_eq!(current(&w.s), candidate);
    }
}

#[test]
fn reviewed_split_and_reunion_use_the_target_parent_despite_concurrent_edits() {
    for reunion in [false, true] {
        let w = start_with(terminal(&RamDisk::new()), 1);
        if reunion {
            w.mode(2).unwrap();
        }
        let source = w.fork();
        w.mode(if reunion { 1 } else { 2 }).unwrap();
        let source_rows = current(&w.s);
        let b = w.s.branches();
        b.switch(MAIN).unwrap();
        w.price(72);
        let review = b.review(source).unwrap();
        assert!(!review.fast_forward());
        let shown = review.with_candidate(|view| histories(view)).unwrap();
        assert_eq!(shown, source_rows);
        b.ref_transaction().unwrap().land(review, None).unwrap();
        assert_eq!(current(&w.s), shown);
        assert_eq!(w.s.pin().unwrap().row(shown[0].entity).unwrap().price, 72);
    }
}

#[test]
fn a_withheld_split_does_not_change_visible_occurrences_or_errors() {
    let twin = |split| {
        let w = start_with(terminal(&RamDisk::new()), 0);
        let other = principal(&w.home, "other", OWNER);
        let private = ScopeKey::named("private");
        grant(
            &w.home,
            ("private", other),
            OWNER,
            GrantTarget::Scope(private),
        );
        let s = w.home.session(other).unwrap();
        let (hidden, _) = s
            .act::<Ship, _>(Run::Fresh, other, None, |d| {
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
        if split {
            s.act::<Ship, _>(Run::Fresh, other, None, |d| d.set(hidden, Order::MODE, 2))
                .and_then(Acted::executed)
                .unwrap();
        }
        assert!(current(&w.s).is_empty());
        let stats = || {
            w.home
                .diagnostics()
                .settlement_stats::<Pack>(Some(hidden.id()))
                .unwrap()
                .executions
        };
        let before = stats();
        let refused = w.mode(2).unwrap_err().to_string();
        w.mode(1).unwrap();
        let root = current(&w.s)[0].name;
        assert_eq!(
            w.s.pin().unwrap().produced::<Pack, _>(w.order).unwrap(),
            Some(0)
        );
        w.mode(2).unwrap();
        w.mode(0).unwrap();
        w.mode(1).unwrap();
        let next = current(&w.s)[0].name;
        assert_ne!(root, next);
        assert_eq!(stats(), before);
        (
            refused.into_bytes(),
            root.id().to_bytes(),
            next.id().to_bytes(),
        )
    };
    assert_eq!(twin(false), twin(true));
}

#[test]
fn sibling_slots_are_private_and_a_departing_id_cannot_read_current_output() {
    let w = start_with(terminal(&RamDisk::new()), 1);
    let before = current(&w.s);
    let (other, _) =
        w.s.act::<Ship, _>(Run::Fresh, w.s.principal(), None, |d| {
            d.insert(Order {
                account: w.owner,
                mode: 0,
                price: 100,
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(
        w.s.pin().unwrap().produced::<Pack, _>(other).unwrap(),
        Some(0)
    );
    let stats = || {
        w.home
            .diagnostics()
            .settlement_stats::<Pack>(Some(other.id()))
            .unwrap()
            .executions
    };
    let baseline = stats();
    w.price(67);
    assert_eq!(stats(), baseline);
    assert!(w.mode(99).is_err());
    assert_eq!(current(&w.s), before);
}

#[test]
fn a_merge_carries_consumed_births_before_a_new_root() {
    let w = start_with(terminal(&RamDisk::new()), 0);
    let source = w.fork();
    w.mode(1).unwrap();
    let consumed = current(&w.s)[0].name;
    w.mode(2).unwrap();
    w.mode(0).unwrap();
    w.mode(1).unwrap();
    let expected = current(&w.s);
    let b = w.s.branches();
    b.switch(MAIN).unwrap();
    w.price(72);
    let review = b.review(source).unwrap();
    let shown = review.with_candidate(|view| histories(view)).unwrap();
    assert_eq!(shown, expected);
    b.ref_transaction().unwrap().land(review, None).unwrap();
    assert_eq!(current(&w.s), expected);
    assert!(matches!(
        w.s.pin()
            .unwrap()
            .resolve_name(consumed, NameSelection::Exact)
            .unwrap(),
        ResolvedName::Retired { .. }
    ));
}

#[test]
fn publishing_a_preview_keeps_the_departing_image_and_runs_nothing() {
    let calls = Arc::new(AtomicUsize::new(0));
    let w = start_with(counted(&RamDisk::new(), calls.clone()), 1);
    let root = current(&w.s)[0].name;
    let (shown, prepared) =
        w.s.prepare_preview::<Ship, _, _>(
            Run::Fresh,
            w.s.principal(),
            None,
            |d| d.set(w.order, Order::MODE, 2),
            |_, head| histories(head),
        )
        .and_then(worth_query_host::PreparedPreview::settled)
        .unwrap();
    assert_eq!(shown.len(), 2);
    assert!(shown.iter().all(|p| p.parents == [root]));
    let before = calls.load(Ordering::Relaxed);
    w.s.publish_preview(prepared).unwrap();
    assert_eq!(current(&w.s), shown);
    assert_eq!(calls.load(Ordering::Relaxed), before);
}

#[test]
fn a_renewable_root_preserves_only_the_unconsumed_holder() {
    use crate::suite::lean_vectors::{definition, numbers};
    let w = start_with(terminal(&RamDisk::new()), 1);
    let original = current(&w.s)[0].entity;
    let mut ids = vec![original];
    w.price(72);
    ids.push(current(&w.s)[0].entity);
    for steps in [&[0, 1][..], &[2, 0, 1][..]] {
        for &step in steps {
            w.mode(step).unwrap();
        }
        ids.push(current(&w.s)[0].entity);
    }
    let model =
        include_str!("../../../../../../proofs/lean/composition/reference_cohort/CohortNames.lean");
    let trace = ids
        .into_iter()
        .map(|id| u64::from(id != original))
        .collect::<Vec<_>>();
    assert_eq!(trace, numbers(definition(model, "lineageVector")));
}

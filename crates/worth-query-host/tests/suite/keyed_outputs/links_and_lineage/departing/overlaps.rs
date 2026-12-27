//! Both branches can move the shipments of one writer. A shipment both
//! moved stays as the target has it. One that a single side moved lands.
use super::suppressed::merged;
use super::*;

/// Shipments `a` and `b` share a writer. The last digit of the mode counts
/// the parts of `a`, and that of the price the parts of `b`. The rest of the
/// mode reaches every row. While `peeks`, a reunited `a` beside three parts
/// of `b` makes the writer try its own stage and catch the refusal.
fn shipments(peeks: bool) -> World {
    let home = Home::<Shipping>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce_terminal_rows::<Pack, Order>(0, move |r, id, rows| {
            let (mode, price) = (r.field(id, Order::MODE)?, r.field(id, Order::PRICE)?);
            let prior = r.departing::<Package>()?;
            for p in prior.iter().filter(|p| p.key() == [b'a', 0]) {
                if peeks && price % 10 == 3 {
                    let _ = r.name_of(p.entity.id());
                }
            }
            for (root, count) in [(b'a', mode % 10), (b'b', price % 10)] {
                let held: Vec<_> = prior.iter().filter(|p| p.key()[0] == root).collect();
                let keys: Vec<_> = held.iter().map(|p| p.key()).collect();
                let package = |index: u8| Package {
                    part: u64::from(root) * 10 + u64::from(index),
                    price: mode / 10,
                };
                match (count, keys.as_slice()) {
                    (0, _) => {}
                    (1, []) => {
                        let slot = rows.put(&[root], package(0))?;
                        rows.name(slot, NamePlan::renewable_birth::<Names>(&[root]))?;
                    }
                    (1, [one]) => drop(rows.put(one, package(0))?),
                    (1, parts) => {
                        let slot = rows.put(&[root, 0], package(0))?;
                        rows.name(slot, NamePlan::merge(parts))?;
                    }
                    (_, [one]) => {
                        for index in 1..=u8::try_from(count).unwrap() {
                            let side = Side {
                                index: index.into(),
                            };
                            let slot = rows.put(&[root, index], package(index))?;
                            rows.name(slot, NamePlan::split::<Names, _>(one, Role::Side, side))?;
                        }
                    }
                    (_, parts) => {
                        for key in parts {
                            rows.put(key, package(key[1]))?;
                        }
                    }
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
    let w = start_with(home, 1);
    w.price(1);
    assert_eq!(current(&w.s).len(), 2);
    w
}

#[test]
fn overlapping_splits_of_one_shipment_keep_the_parts_the_target_made() {
    for (theirs, ours) in [(2, 3), (3, 2)] {
        let w = shipments(false);
        let source = w.fork();
        w.mode(theirs).unwrap();
        w.mode(1).unwrap();
        assert_eq!(current(&w.s)[0].parents.len() as u64, theirs);
        w.s.branches().switch(MAIN).unwrap();
        w.mode(ours).unwrap();
        let parts = current(&w.s);
        assert_eq!(parts.len() as u64, ours + 1);
        assert_eq!(merged(&w, source), parts);
        w.mode(10 + ours).unwrap();
        assert_eq!(current(&w.s), parts);
    }
}

#[test]
fn a_reunion_lands_beside_another_shipment_only_the_target_split() {
    let w = shipments(false);
    let source = w.fork();
    w.mode(2).unwrap();
    // The source also edits the row of the shipment it left whole.
    w.mode(11).unwrap();
    let joined = current(&w.s).remove(0);
    assert_eq!(joined.parents.len(), 2);
    note_and_reserve(&w, joined.entity);
    w.s.branches().switch(MAIN).unwrap();
    w.price(3);
    let mut expected = current(&w.s);
    assert_eq!(expected.len(), 4);
    expected[0] = joined.clone();
    assert_eq!(merged(&w, source), expected);
    let pin = w.s.pin().unwrap();
    assert!(pin.edge::<Note>(w.manifest, joined.entity).unwrap());
    assert!(pin.edge::<Reserved>(w.manifest, joined.entity).unwrap());
    assert!(expected
        .iter()
        .all(|p| pin.row(p.entity).unwrap().price == 1));
}

fn note_and_reserve(w: &World, id: EntityRef<Package>) {
    w.reserve(id);
    w.s.act::<Ship, _>(Run::Fresh, w.s.principal(), None, |d| {
        d.relate::<Note>(w.manifest, id)
    })
    .and_then(Acted::executed)
    .unwrap();
}

#[test]
fn a_read_of_the_writers_own_stage_refuses_a_merge_the_target_slots_would_allow() {
    let w = shipments(true);
    let source = w.fork();
    w.mode(2).unwrap();
    w.mode(1).unwrap();
    let b = w.s.branches();
    b.switch(MAIN).unwrap();
    w.price(3);
    let (before, held) = (w.s.pin().unwrap().commit(), current(&w.s));
    let shown = b.preview_merge(source, None).and_then(|review| {
        let choices = review.resolutions();
        review.with_candidate(&choices, |v| histories(v))
    });
    let landed = b.merge_branch(source, None, None, None);
    for refused in [shown.map(drop), landed.map(drop)] {
        let refusal = refused.unwrap_err().to_string();
        assert!(refusal.contains("strict predecessor order"), "{refusal}");
    }
    assert_eq!(w.s.pin().unwrap().commit(), before);
    assert_eq!(current(&w.s), held);
}

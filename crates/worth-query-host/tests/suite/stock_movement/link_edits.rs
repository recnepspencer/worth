use super::*;

#[test]
fn a_concurrent_target_delete_is_reviewed_once_on_the_source_field() -> Test {
    for linking in [Side::Target, Side::Source] {
        for keep in [Side::Target, Side::Source] {
            let Stock { s, bins, item } = Stock::new(false)?;
            let branches = s.branches();
            let fork = branches.create("diverge")?;
            for (branch, side) in [(fork, Side::Source), (MAIN, Side::Target)] {
                branches.switch(branch)?;
                s.act::<Move, _>(Run::Fresh, s.principal(), None, |d| {
                    if linking == side {
                        d.set(item, Movement::BIN, Some(bins[0]))
                    } else {
                        d.delete(bins[0])
                    }
                })?
                .executed()?;
            }
            let mut review = branches.review(fork)?;
            assert_eq!(review.edge_conflicts().count(), 0);
            let [conflict] = review.field_conflicts() else {
                return Err("expected a reference conflict".into());
            };
            assert_eq!(conflict.is(Movement::BIN), Some(item));
            let conflict = conflict.clone();
            review.choose(&conflict, keep)?;
            assert!(matches!(
                branches.land(review, None)?,
                LandingOutcome::Landed { .. }
            ));
            if keep == linking {
                check(&s, item, bins, Some(bins[0]))?;
                assert_eq!(s.pin()?.row(bins[0])?.aisle, 1);
            } else {
                let pin = s.pin()?;
                assert!(pin.get(bins[0])?.is_none());
                assert_eq!(pin.row(item)?.bin, None);
                assert!(pin.neighbors::<Destination>(item, 2)?.steps().is_empty());
            }
        }
    }
    Ok(())
}

#[test]
fn edit_vector_matches_source_field_and_both_directions_through_deletion() -> Test {
    use super::super::lean_vectors::{definition, numbers};
    let lean = include_str!("../../../../../proofs/lean/relational/ReferenceAdmission.lean");
    let stock = Stock::new(false)?;
    let [a, b, _] = stock.bins;
    let mut observed = Vec::new();
    for op in numbers(definition(lean, "editScript")) {
        if op == 3 {
            stock.merge_delete()?;
        } else {
            let next = match op {
                0 => None,
                1 => Some(a),
                2 => Some(b),
                _ => return Err("unknown edit".into()),
            };
            stock
                .s
                .act::<Move, _>(Run::Fresh, stock.s.principal(), None, |d| {
                    d.set(stock.item, Movement::BIN, next)
                })?
                .executed()?;
        }
        let pin = stock.s.pin()?;
        let row = pin.get(stock.item)?;
        let mut field = 0;
        let mut forward = 0;
        let mut reverse = 0;
        for (bit, bin) in [(1, a), (2, b)] {
            if row
                .as_ref()
                .is_some_and(|movement| movement.bin == Some(bin))
            {
                field = bit;
            }
            if pin.edge::<Destination>(stock.item, bin)? {
                forward |= bit;
            }
            let incoming = pin.neighbors_in::<Destination>(bin, 2)?;
            if !incoming.steps().is_empty() {
                assert_eq!(incoming.steps().len(), 1);
                assert_eq!(incoming.steps()[0].1.id()?, stock.item);
                reverse |= bit;
            }
        }
        observed.extend([u64::from(row.is_some()), field, forward, reverse]);
    }
    assert_eq!(observed, numbers(definition(lean, "editVector")));
    Ok(())
}

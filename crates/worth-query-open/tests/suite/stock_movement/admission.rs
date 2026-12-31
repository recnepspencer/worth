use super::*;
use worth_query_ops::OpsReadExt;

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
                .act(Run::fresh(stock.s.principal(), Move {}), |d, _| {
                    d.set(stock.item, Movement::BIN, next)
                })?
                .executed()?;
        }
        let pin = stock.s.pin()?;
        let row = pin.get_row(stock.item)?;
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

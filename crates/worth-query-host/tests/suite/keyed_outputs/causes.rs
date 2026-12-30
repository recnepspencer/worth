use super::*;
use crate::suite::one_job::PersistOnce;

#[test]
fn causal_tax_reads_the_emitted_charge_total_before_its_writer() {
    let (home, s, invoice) = start(&RamDisk::new());
    let charge = charges(&s)[0];
    let pin = s.pin().unwrap();
    let ids = [charge.id()];
    let reading =
        worth_query_host::Reading::for_rows(b"tax", &ids).publishes(invoice, Invoice::REVISION);
    home.save::<Summary>(&pin, reading, |r, _| {
        Ok(r.produced::<Tax, _>(charge)?.unwrap())
    })
    .unwrap();
    let budget = worth_query_host::CausalBudget {
        max_nodes: 32,
        max_depth: 8,
    };
    let tree = pin
        .why_derived(invoice, Invoice::REVISION, budget)
        .unwrap()
        .unwrap();
    assert!(
        tree.edges
            .contains(&(tree.root, (charge.id(), Charge::TOTAL.id()))),
        "{tree:?}"
    );
}

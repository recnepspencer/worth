use super::*;
use crate::suite::one_job::SaveOnce;
use worth_query_ops::PinnedSnapshotOpsExt;

#[test]
fn causal_tax_reads_the_emitted_charge_total_before_its_writer() {
    let (home, s, invoice) = start(&RamDisk::new());
    let charge = charges(&s)[0];
    let pin = s.pin().unwrap();
    let shown_on = invoice;
    home.save::<Summary>(&pin, Taxed { charge, shown_on })
        .unwrap();
    let budget = worth_query_ops::CausalBudget {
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

//! Purchase order links remain consistent after a refused edit and replay.
use worth_query_decl::ProgramDecl;
use worth_query_host::{Run, SnapshotRead};
use worth_query_open::RamDisk;
use worth_query_ops::{Direction, Watch};
use worth_workshop::{line_ref, order_ref, DraftOrder, LineOf, PoLine, PurchaseOrder, Workshop};

type Test = Result<(), Box<dyn std::error::Error>>;

#[test]
fn purchase_lines_cannot_move_one_side_of_the_link() -> Test {
    let program = ProgramDecl::of::<Workshop>()?;
    program.require_relation_coverage::<PurchaseOrder>(
        Direction::Incoming,
        [Watch::links::<LineOf>()],
    )?;
    program.require_relation_coverage::<PoLine>(Direction::Outgoing, [Watch::links::<LineOf>()])?;
    assert!(program
        .require_relation_coverage::<PurchaseOrder>(Direction::Incoming, [])
        .is_err());
    let disk = RamDisk::new();
    let (home, _) = super::merge_candidates::open(&disk)?;
    let buyer = super::merge_candidates::buyer(&home, "author")?;
    super::merge_candidates::draft(&buyer)?;
    let (line, po) = (line_ref(1, 1), order_ref(1));
    let head = buyer.pin()?.commit();
    let result = buyer.act(Run::fresh(line, DraftOrder {}), |d, _| {
        d.set(line, PoLine::PO, order_ref(2))
    });
    assert!(result.is_err());
    assert_eq!(buyer.pin()?.commit(), head);
    drop((buyer, home));
    disk.crash();
    let (home, report) = super::merge_candidates::open(&disk)?;
    assert!(report.replayed > 0);
    use worth_query_ops::OpsReadExt;
    let pin = super::merge_candidates::buyer(&home, "auditor")?.pin()?;
    assert!(pin.edge::<LineOf>(line, po)?);
    assert_eq!(pin.row(line)?.po, po);
    Ok(())
}

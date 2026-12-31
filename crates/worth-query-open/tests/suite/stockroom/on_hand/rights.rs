use super::*;
use worth_query_ops::PinnedSnapshotOpsExt;

#[test]
fn rights_alone_decide_disclosure_and_hidden_edits_never_wake_a_reading() -> Result<(), Error> {
    let home = open(&RamDisk::new(), 2)?;
    let (s, owner) = setup(&home)?;
    let clerk = home.session(principal(&home, "clerk", VIEWER))?;
    let outside = home.session(entrant(&home, "outside"))?;
    let at = worth_query_decl::lowering::GroupRef::<ByBin>::new(owner, (7,));
    let mut calls = 0;
    let mut observations = Vec::new();
    for count in [0, 1, 3] {
        for n in (count / 2)..count {
            insert(&s, owner, n, 2)?;
        }
        let diagnostics = worth_query_ops::OpsHome::new(&home).diagnostics();
        let before = diagnostics.reduction_reads();
        assert_eq!(diagnostics.reading_stats().marked, 0);
        let job = clerk
            .pin()?
            .compute_job(budget(100_000, 1 << 20), CancellationSource::new().token())?;
        let (hidden, work) = job.run(|ctx| ctx.snapshot().reduction::<StockValue>(&at))?;
        assert_eq!(hidden, Reduced::Undisclosed);
        observations.push((encode_column(&hidden).unwrap().into_vec(), work));
        assert_eq!(
            outside.pin()?.reduction::<OnHand>(&at)?,
            Reduced::Undisclosed
        );
        let pin = clerk.pin()?;
        let ask = || pin.once::<CostReading>(owner);
        let (cost, ran) = runs::<_, CostReading, _>(&home, &pin, ask);
        assert_eq!(cost?, Reduced::Undisclosed);
        calls += ran;
        assert_eq!(calls, 1);
        assert_eq!(pin.reduction::<ReceiptCost>(&at)?, Reduced::Undisclosed);
        assert_eq!(diagnostics.reduction_reads(), before);
        assert_eq!(pin.output::<BelowReorder>(owner)?, Some(count < 3));
        assert!(matches!(
            pin.output::<Expensive>(owner),
            Err(ref e) if e.code() == "HOST_WITHHELD"));
        let expected = (0..count).fold(ExactSum::empty(), |a, _| a.combine(&ExactSum::of(2)));
        assert_eq!(pin.reduction::<OnHand>(&at)?, Reduced::Complete(expected));
        assert_eq!(diagnostics.reduction_reads(), before + 1);
        let Reduced::Complete(cost) = s.pin()?.reduction::<StockValue>(&at)? else {
            panic!("owner lost cost")
        };
        assert_eq!(s.pin()?.output::<Expensive>(owner)?, Some(count > 0));
        assert_eq!(cost.total(), Some((count, i128::from(count) * 50)));
    }
    assert!(observations.windows(2).all(|w| w[0] == w[1]));
    Ok(())
}

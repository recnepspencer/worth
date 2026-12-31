use worth_query_host::Error;
use worth_query_host::SnapshotRead;
use worth_query_ops::MergeDecision;
use worth_query_ops::OpsReadExt;
use worth_query_ops::PinnedSnapshotOpsExt;

/// Observations of two histories differing in an inaccessible commit,
/// a withheld write and the identity of a hidden source branch.
#[test]
fn field_history_and_snapshot_diffs_hide_undisclosed_changes() -> Result<(), Error> {
    use super::super::super::governed_home::{
        administer, administrator, allow, open, register, Edit, Item, SetClock, OPEN, SEALED, START,
    };
    use std::sync::Arc;
    use worth_query_decl::Ability;
    use worth_query_host::{Acted, ChangeKind, GrantTarget, Run, MAIN};
    use worth_query_open::RamDisk;
    let observe = |hidden: bool| -> Result<_, Error> {
        let home = open(&RamDisk::new(), &Arc::new(SetClock::at(START)));
        let admin = administrator(&home, MAIN);
        let writer = home.session(admin)?;
        let (row, _) = writer
            .act(Run::fresh(admin, Edit {}), |w, _| {
                w.in_scope(OPEN).insert(Item { amount: 1, cost: 2 })
            })
            .and_then(Acted::executed)?;
        if hidden {
            writer.branches().create("other")?;
        }
        let source = writer.branches().create("source")?;
        administer(&home, admin, source);
        let who = register(&home, "reader");
        allow(
            &home,
            "rows",
            who,
            &[Ability::Read],
            GrantTarget::Scope(OPEN),
        );
        allow(
            &home,
            "enter",
            who,
            &[Ability::Enter],
            GrantTarget::Branch(MAIN),
        );
        let reader = home.session(who)?;
        let before = reader.pin()?;
        writer
            .act(Run::fresh(admin, Edit {}), |w, _| {
                w.in_scope(SEALED).insert(Item { amount: 9, cost: 9 })
            })
            .and_then(Acted::executed)?;
        if hidden {
            writer
                .act(Run::fresh(admin, Edit {}), |w, _| {
                    w.in_scope(SEALED).insert(Item { amount: 7, cost: 8 })
                })
                .and_then(Acted::executed)?;
        }
        assert!(reader.pin()?.diff_from(&before)?.is_empty());
        writer.branches().switch(source)?;
        writer
            .act(Run::fresh(admin, Edit {}), |w, _| {
                if hidden {
                    w.set(row, Item::COST, 17)?;
                }
                w.set(row, Item::AMOUNT, 3)
            })
            .and_then(Acted::executed)?;
        writer.branches().switch(MAIN)?;
        writer.branches().merge_branch(source, None, None)?;
        let pin = reader.pin()?;
        assert_eq!(pin.view(row)?.amount, 3);
        assert!(pin.why_changed(row, Item::AMOUNT, 1)?.is_empty());
        assert_eq!(pin.why_merged(row, Item::AMOUNT)?, None);
        allow(
            &home,
            "accounts",
            who,
            &[Ability::Read],
            GrantTarget::Branch(MAIN),
        );
        assert!(pin.why_changed(row, Item::COST, 10)?.is_empty());
        assert_eq!(pin.why_merged(row, Item::COST)?, None);
        let merge = pin
            .why_merged(row, Item::AMOUNT)?
            .expect("the disclosed amount has a merge decision");
        assert_eq!(merge.source_branch, None);
        assert_eq!(merge.decision, MergeDecision::TookSource);
        let history = pin.why_changed(row, Item::AMOUNT, 10)?;
        let values: Vec<_> = history
            .iter()
            .map(|r| (r.after, r.actor, r.merge_decision))
            .collect();
        assert_eq!(
            values,
            [(Some(3), None, Some(merge.decision)), (Some(1), None, None)]
        );
        let diff = pin.diff_from(&before)?;
        assert_eq!(diff.len(), 1);
        assert_eq!(
            diff[0].kind,
            ChangeKind::Updated {
                fields: vec![Item::AMOUNT.id()]
            }
        );
        // Source rights may change without a change to the target pin.
        allow(
            &home,
            "source",
            who,
            &[Ability::Enter, Ability::Read],
            GrantTarget::Branch(source),
        );
        assert_eq!(
            pin.why_merged(row, Item::AMOUNT)?
                .and_then(|m| m.source_branch),
            Some(source)
        );
        home.govern(|tx| {
            tx.revoke(
                GrantTarget::Branch(source),
                worth_query_host::grant_named(b"source"),
            )
        })?;
        assert_eq!(pin.why_merged(row, Item::AMOUNT)?, Some(merge));
        Ok((
            values,
            merge,
            diff.into_iter().map(|row| row.kind).collect::<Vec<_>>(),
        ))
    };
    assert_eq!(observe(false)?, observe(true)?);
    Ok(())
}

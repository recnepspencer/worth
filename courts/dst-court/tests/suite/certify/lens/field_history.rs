/// Observations of two histories differing in an inaccessible commit,
/// a withheld write and the identity of a hidden source branch.
#[test]
fn field_history_and_snapshot_diffs_hide_undisclosed_changes() {
    use super::super::super::governed_home::{
        administer, administrator, allow, open, register, Edit, Item, SetClock, OPEN, SEALED, START,
    };
    use std::sync::Arc;
    use worth_query_host::{
        Ability, Acted, ChangeKind, GrantTarget, MergeDecision, RamDisk, Resolutions, Run, MAIN,
    };
    let observe = |hidden: bool| {
        let home = open(&RamDisk::new(), &Arc::new(SetClock::at(START)));
        let admin = administrator(&home, MAIN);
        let writer = home.session(admin).unwrap();
        let (row, _) = writer
            .act::<Edit, _>(Run::Fresh, admin, None, |w| {
                w.in_scope(OPEN).insert(Item { amount: 1, cost: 2 })
            })
            .and_then(Acted::executed)
            .unwrap();
        if hidden {
            writer.branches().create("other").unwrap();
        }
        let source = writer.branches().create("source").unwrap();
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
        let reader = home.session(who).unwrap();
        let before = reader.pin().unwrap();
        writer
            .act::<Edit, _>(Run::Fresh, admin, None, |w| {
                w.in_scope(SEALED).insert(Item { amount: 9, cost: 9 })
            })
            .and_then(Acted::executed)
            .unwrap();
        if hidden {
            writer
                .act::<Edit, _>(Run::Fresh, admin, None, |w| {
                    w.in_scope(SEALED).insert(Item { amount: 7, cost: 8 })
                })
                .and_then(Acted::executed)
                .unwrap();
        }
        assert!(reader.pin().unwrap().diff_from(&before).unwrap().is_empty());
        writer.branches().switch(source).unwrap();
        writer
            .act::<Edit, _>(Run::Fresh, admin, None, |w| {
                if hidden {
                    w.set(row, Item::COST, 17)?;
                }
                w.set(row, Item::AMOUNT, 3)
            })
            .and_then(Acted::executed)
            .unwrap();
        writer.branches().switch(MAIN).unwrap();
        writer
            .branches()
            .merge_branch(source, &Resolutions::new(), None, None)
            .unwrap();
        let pin = reader.pin().unwrap();
        assert_eq!(pin.row(row).unwrap().amount, 3);
        assert!(pin.why_changed(row, Item::AMOUNT, 1).unwrap().is_empty());
        assert_eq!(pin.why_merged(row, Item::AMOUNT).unwrap(), None);
        allow(
            &home,
            "accounts",
            who,
            &[Ability::Read],
            GrantTarget::Branch(MAIN),
        );
        assert!(pin.why_changed(row, Item::COST, 10).unwrap().is_empty());
        assert_eq!(pin.why_merged(row, Item::COST).unwrap(), None);
        let merge = pin.why_merged(row, Item::AMOUNT).unwrap().unwrap();
        assert_eq!(merge.source_branch, None);
        assert_eq!(merge.decision, MergeDecision::TookSource);
        let history = pin.why_changed(row, Item::AMOUNT, 10).unwrap();
        let values: Vec<_> = history
            .iter()
            .map(|r| (r.after, r.actor, r.merge_decision))
            .collect();
        assert_eq!(
            values,
            [(Some(3), None, Some(merge.decision)), (Some(1), None, None)]
        );
        let diff = pin.diff_from(&before).unwrap();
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
            pin.why_merged(row, Item::AMOUNT)
                .unwrap()
                .unwrap()
                .source_branch,
            Some(source)
        );
        let governance = home.governance();
        governance
            .revoke(GrantTarget::Branch(source), governance.grant_id(b"source"))
            .unwrap();
        assert_eq!(pin.why_merged(row, Item::AMOUNT).unwrap().unwrap(), merge);
        (
            values,
            merge,
            diff.into_iter().map(|row| row.kind).collect::<Vec<_>>(),
        )
    };
    assert_eq!(observe(false), observe(true));
}

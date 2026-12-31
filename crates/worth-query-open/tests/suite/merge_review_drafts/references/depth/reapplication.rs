use super::*;
use worth_query_ops::{OpsReadExt, OpsSessionBranchesExt, OpsSessionExt};

#[test]
fn reapplying_a_merge_follows_the_selected_lot_through_its_parents() {
    reapply_posting(false);
}

#[test]
fn reapplying_a_merge_cannot_rebind_a_withdrawn_lot_to_its_replacement() {
    reapply_posting(true);
}

fn reapply_posting(replace: bool) {
    let home = open(&RamDisk::new(), config(), &Default::default());
    let who = principal(&home, "clerk", OWNER);
    let s = home.session(who).unwrap();
    let (book, receipt) = inactive_receipt(&s, who);
    let branches = s.branches();
    let head = || s.pin().unwrap().commit();
    let lot = || {
        s.pin().unwrap().query(Lots).unwrap().rows()[0]
            .id()
            .unwrap()
    };
    let active = |value| {
        s.act(Run::fresh(who, Edit {}), |d, _| {
            d.set(receipt, ReceiptRow::ACTIVE, value)
        })
        .unwrap();
    };
    let check_posting = |expected| {
        let pin = s.pin().unwrap();
        let postings = pin.query(Postings).unwrap();
        assert_eq!(postings.rows().len(), 1);
        let id = postings.rows()[0].id().unwrap();
        assert_eq!(pin.row(id).unwrap().lot, Some(expected));
        assert!(pin.edge::<Debit>(id, expected).unwrap());
    };

    let dev = branches.create("dev").unwrap();
    branches.switch(MAIN).unwrap();
    let fork = if replace {
        active(true);
        branches.create("hotfix").unwrap()
    } else {
        let fork = branches.create("hotfix").unwrap();
        branches.switch(MAIN).unwrap();
        active(true);
        fork
    };
    branches.switch(MAIN).unwrap();
    let (first, original) = (head(), lot());
    branches.switch(dev).unwrap();
    active(true);
    let (birth, other) = (head(), lot());
    assert_ne!(original, other);
    if !replace {
        branches.switch(fork).unwrap();
        active(true);
        let independent = lot();
        branches.merge_branch(dev, None, None).unwrap();
        assert_eq!(lot(), independent);
        branches.switch(dev).unwrap();
    }
    let (issue, _) = s
        .act(Run::fresh(who, Edit {}), |d, _| {
            d.insert(Issue {
                book,
                number: 7,
                count: 1,
                bound: true,
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    let source = head();
    check_posting(other);
    branches.switch(MAIN).unwrap();
    branches.merge_branch(dev, None, None).unwrap();
    let selected = head();
    assert_eq!(
        s.commit_info(selected).unwrap().unwrap().parents(),
        &[first, source]
    );
    assert_eq!(lot(), original);
    check_posting(original);
    if replace {
        // Make the intervening merge legal without a surviving posting.
        s.act(Run::fresh(who, Edit {}), |d, _| d.delete(issue))
            .unwrap();
    }
    branches.switch(fork).unwrap();
    if replace {
        assert_eq!(lot(), original);
        active(false);
        assert!(s.pin().unwrap().query(Lots).unwrap().rows().is_empty());
        active(true);
    }
    let (into, local) = (head(), lot());
    assert_ne!(local, original);
    assert_ne!(local, other);
    assert_eq!(
        branches.divergence(MAIN).unwrap().bases,
        [if replace { first } else { birth }]
    );
    branches.merge_branch(MAIN, None, None).unwrap();
    if !replace {
        check_posting(local);
    }
    s.history().undo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(head(), into);
    assert!(s.pin().unwrap().query(Postings).unwrap().rows().is_empty());
    let result = branches.reapply_undone_merge(selected).map(drop);
    if replace {
        if result.is_ok() {
            check_posting(local);
            panic!("reapplication rebound {original:?} to replacement {local:?}");
        }
        assert!(
            matches!(&result, Err(__e) if __e.code() == "REL_BROKEN_REFERENCE"),
            "{result:?}"
        );
        assert_eq!(head(), into);
        assert!(s.pin().unwrap().query(Postings).unwrap().rows().is_empty());
    } else {
        result.unwrap();
        check_posting(local);
        let record = s.commit_info(head()).unwrap().unwrap();
        assert_eq!(record.parents(), &[into, source]);
        assert_eq!(record.replayed_from(), Some(selected));
    }
    assert_eq!(lot(), local);
}

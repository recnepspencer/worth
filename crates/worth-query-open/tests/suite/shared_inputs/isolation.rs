use super::*;

#[test]
fn missing_or_duplicate_calculations_refuse_open() {
    let disk = RamDisk::new();
    assert!(matches!(
        builder(&disk).open(),
        Err(ref __e) if __e.code() == "HOST_RECIPE_BINDING"));
    assert!(builder(&disk)
        .bind_shared::<Closed>(total)
        .bind_shared::<Closed>(total)
        .open()
        .is_err());
}

#[test]
fn both_prefixes_and_the_final_group_share_one_closed_answer() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let who = principal(&home, "writer", OWNER);
    let s = home.session(who).unwrap();
    let (out, _) = s
        .act(Run::fresh(Edit::one(BalanceOp::SeedIsolationMain)))
        .and_then(Acted::executed)
        .unwrap();
    let book = out.books[0];
    let first = out.steps[1];
    let second = out.steps[2];
    let readers = [out.steps[3], out.steps[4]];
    let check = |home: &Home<Ledger>, expected, attempts| {
        let pin = home.session(who).unwrap().pin().unwrap();
        for reader in readers {
            assert_eq!(pin.output::<Review>(reader).unwrap(), Some(expected));
        }
        assert_eq!(
            pin.output::<Publish>(&worth_query_decl::lowering::GroupRef::<Bucket>::new(
                book,
                (1,)
            ))
            .unwrap(),
            Some(expected)
        );
        assert_eq!(
            worth_query_ops::OpsHome::new(home)
                .diagnostics()
                .shared_attempts::<Closed>()
                .unwrap(),
            (attempts, 0)
        );
    };
    check(&home, 23, 1);
    s.act(Run::fresh(Edit::one(BalanceOp::SetStepAmount {
        step: first,
        amount: 4,
    })))
    .and_then(Acted::executed)
    .unwrap();
    check(&home, 27, 2);
    let (out, _) = s
        .act(Run::fresh(Edit::one(BalanceOp::InsertStep {
            book,
            position: 3,
            amount: 5,
        })))
        .and_then(Acted::executed)
        .unwrap();
    let third = out.steps[0];
    check(&home, 47, 3);
    s.act(Run::fresh(Edit::ops(vec![
        BalanceOp::SetStepAmount {
            step: second,
            amount: 5,
        },
        BalanceOp::SetStepAmount {
            step: third,
            amount: 3,
        },
    ])))
    .and_then(Acted::executed)
    .unwrap();
    check(&home, 45, 4);
    s.act(Run::fresh(Edit::one(BalanceOp::DeleteStep { step: third })))
        .and_then(Acted::executed)
        .unwrap();
    check(&home, 33, 5);
    s.act(Run::fresh(Edit::one(BalanceOp::SetBookBasis {
        book,
        basis: 2,
    })))
    .and_then(Acted::executed)
    .unwrap();
    check(&home, 66, 6);
    s.act(Run::fresh(Edit::one(BalanceOp::SetBookRefresh {
        book,
        refresh: 1,
    })))
    .and_then(Acted::executed)
    .unwrap();
    check(&home, 66, 6);
    drop(s);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    drop(home);
    disk.crash();
    let home = open(&disk);
    let s = home.session(who).unwrap();
    let before = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .settlement_stats::<Review>(None)
        .unwrap();
    s.act(Run::fresh(Edit::one(BalanceOp::SetBookRefresh {
        book,
        refresh: 2,
    })))
    .and_then(Acted::executed)
    .unwrap();
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .settlement_stats::<Review>(None)
            .unwrap()
            .since(before)
            .unwrap()
            .settlement
            .executions,
        2
    );
    check(&home, 66, 0);
    s.act(Run::fresh(Edit::one(BalanceOp::SetBookBasis {
        book,
        basis: 0,
    })))
    .and_then(Acted::executed)
    .unwrap();
    check(&home, 0, 1);
    s.act(Run::fresh(Edit::one(BalanceOp::SetBookRefresh {
        book,
        refresh: 3,
    })))
    .and_then(Acted::executed)
    .unwrap();
    check(&home, 0, 1);
    let head = s.pin().unwrap().commit();
    let error = s
        .act(Run::fresh(Edit {
            limit_units: Some(1 << 20),
            limit_bytes: Some(1 << 20),
            cancel: true,
            ops: worth_query_decl::BoundedVec::new(vec![BalanceOp::SetBookBasis {
                book,
                basis: 5,
            }])
            .unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap_err();
    assert_eq!(
        error.interruption(),
        Some(worth_query_host::Interruption::Cancelled)
    );
    assert_eq!(s.pin().unwrap().commit(), head);
    check(&home, 0, 1);
    let mut stopped = 0;
    for _ in 1..=2 {
        let err = s
            .act(Run::fresh(Edit {
                limit_units: Some(1 << 20),
                limit_bytes: Some(1 << 20),
                cancel: false,
                ops: worth_query_decl::BoundedVec::new(vec![BalanceOp::SetBookBasis {
                    book,
                    basis: 99,
                }])
                .unwrap(),
            }))
            .and_then(Acted::executed)
            .unwrap_err();
        assert!(
            matches!(
                err.interruption(),
                Some(worth_query_host::Interruption::BudgetExceeded)
            ),
            "{err:?}"
        );
        assert_eq!(s.pin().unwrap().commit(), head);
        // A stopped leader leaves nothing. A concurrent waiter can lead
        // its own attempt before the wave observes the first stop.
        let (attempts, failures) = worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .shared_attempts::<Closed>()
            .unwrap();
        assert!((1..=2).contains(&(failures - stopped)));
        assert_eq!(attempts, 1 + failures);
        stopped = failures;
    }
}

#[test]
fn a_final_group_is_never_a_ranked_predecessor() {
    let result =
        worth_query_open::HomeBuilder::<Loop>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Step::POSITION, 1, |n| Footprint::Keys(vec![n]))
            .bind_shared::<Closed>(total)
            .bind_row_producer::<Claim>(|_, _, _| Ok(0))
            .bind_producer::<Feedback>(|_, _| Ok(0))
            .bind_producer::<Publish>(|_, _| Ok(0))
            .open();
    let err = result.err().unwrap();
    assert!(
        matches!(err, ref e if e.code() == "HOST_PRODUCER_ORDER"),
        "{err:?}"
    );
}

#[test]
fn equal_inputs_are_isolated_by_owner_and_forgotten_on_withdrawal() {
    let home = open(&RamDisk::new());
    let who = principal(&home, "writer", OWNER);
    let s = home.session(who).unwrap();
    let (out, _) = s
        .act(Run::fresh(Edit::one(BalanceOp::SeedTwoBooks)))
        .and_then(Acted::executed)
        .unwrap();
    let (left, right, id) = (out.books[0], out.books[1], out.steps[0]);
    let check = |expected, attempts| {
        let pin = s.pin().unwrap();
        let value = |book| {
            pin.output::<Publish>(&worth_query_decl::lowering::GroupRef::<Bucket>::new(
                book,
                (1,),
            ))
            .unwrap()
        };
        assert_eq!((value(left), value(right)), (expected, Some(16)));
        assert_eq!(
            worth_query_ops::OpsHome::new(&home)
                .diagnostics()
                .shared_attempts::<Closed>()
                .unwrap(),
            (attempts, 0)
        );
    };
    check(Some(16), 2);
    s.act(Run::fresh(Edit::one(BalanceOp::DeleteStep { step: id })))
        .and_then(Acted::executed)
        .unwrap();
    check(None, 2);
    s.act(Run::fresh(Edit::one(BalanceOp::InsertStep {
        book: left,
        position: 0,
        amount: 8,
    })))
    .and_then(Acted::executed)
    .unwrap();
    check(Some(16), 3);
}

#[test]
fn a_discarded_speculative_answer_cannot_fund_its_retry() {
    assert_retry_refuses(price);
}

#[test]
fn a_discarded_meter_reading_cannot_lower_peak_demand_on_retry() {
    assert_retry_refuses(metered);
}

#[test]
fn only_the_opening_holder_has_paid_whichever_caller_runs_first() {
    assert_reopened_hit(price, 2);
}

#[test]
fn a_reopened_metered_hit_records_both_peaks_for_rehearsal() {
    assert_reopened_hit(metered, 3);
}

#[test]
fn each_rank_and_group_pays_once_for_one_execution_under_both_policies() {
    for policy in policies() {
        let home = ledger(&RamDisk::new(), config().workers(policy), true)
            .bind_shared::<Closed>(total)
            .open()
            .unwrap()
            .0;
        let who = principal(&home, "writer", OWNER);
        let s = home.session(who).unwrap();
        let (out, _) = s
            .act(Run::fresh(Edit::one(BalanceOp::SeedIsolationMain)))
            .and_then(Acted::executed)
            .unwrap();
        let book = out.books[0];
        let readers = [out.steps[3], out.steps[4]];
        let pin = s.pin().unwrap();
        for reader in readers {
            assert_eq!(pin.output::<Review>(reader).unwrap(), Some(23));
        }
        assert_eq!(
            pin.output::<Publish>(&worth_query_decl::lowering::GroupRef::<Bucket>::new(
                book,
                (1,)
            ))
            .unwrap(),
            Some(23)
        );
        assert_eq!(
            worth_query_ops::OpsHome::new(&home)
                .diagnostics()
                .shared_attempts::<Closed>()
                .unwrap(),
            (1, 0)
        );
    }
}

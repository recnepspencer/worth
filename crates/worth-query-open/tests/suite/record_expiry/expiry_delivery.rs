use super::*;
use worth_query_ops::OpsDraftAdvancedExt;

#[test]
fn governance_record_write_rejects_mismatched_encoded_key() {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
    let config = HomeConfig::new(HOME, clock, CursorKey::new([12; 32]));
    let (home, _) =
        worth_query_open::HomeBuilder::<Auth>::new(RamMedia::new(&RamDisk::new()), config)
            .open()
            .unwrap();
    let admin = home
        .govern(|tx| tx.set_principal(b"admin", true))
        .unwrap()
        .0;
    let scope = ScopeKey::named("public");
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"admin-all"),
            admin,
            Rights::of(&[
                Ability::Enter,
                Ability::Read,
                Ability::Write,
                Ability::Commit,
                Ability::Fork,
                Ability::Delete,
            ]),
            GrantTarget::Branch(MAIN),
        ))
    })
    .unwrap();
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"admin-scope"),
            admin,
            Rights::of(&[Ability::Read, Ability::Write]),
            GrantTarget::Scope(scope),
        ))
    })
    .unwrap();
    let session = home.session(admin).unwrap();
    let (item_a, item_b) = session
        .act(Run::fresh(admin, Begin {}), |d, _| {
            d.in_scope(scope);
            let a = d.insert(Item { title: text("a") })?;
            let b = d.insert(Item { title: text("b") })?;
            Ok((Principal::new(a.id()), Principal::new(b.id())))
        })
        .and_then(Acted::executed)
        .unwrap()
        .0;
    let branch = session
        .branches()
        .fork(
            "mismatched-key-test",
            worth_query_host::DurabilityPolicy::PowerLossDurable,
            worth_query_host::ForkGrantCeiling::inherit_all(),
        )
        .unwrap();

    // Writing a record whose key fields encode to `item_b` under key address
    // `item_a` must be rejected atomically without deleting `branch`.
    let res = worth_query_ops::OpsHome::new(&home).delete_branch_with_record::<ItemNote>(
        &session,
        branch,
        &[Value::Entity(item_a.id())],
        move |_| {
            Ok(Some(ItemNote {
                item: item_b,
                note: text("mismatched"),
            }))
        },
    );
    assert!(
        res.is_err(),
        "governance_record_write must reject a record whose encoded key differs from its target address"
    );
    assert!(
        session
            .branches()
            .list("mismatched-key-test")
            .unwrap()
            .into_iter()
            .any(|(_, b)| b == branch),
        "rejected atomic delete must leave the branch intact"
    );
    let rows = session
        .act(Run::fresh(admin, Begin {}), |d, _| {
            Ok(d.scan_records::<ItemNote>(b"", None, 16, None)?.items.len())
        })
        .and_then(Acted::executed)
        .unwrap()
        .0;
    assert_eq!(rows, 0);
}

#[test]
fn a_waiting_worker_is_told_of_a_record_that_expires_before_its_next_turn() {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
    let config = HomeConfig::new(HOME, clock.clone(), CursorKey::new([9; 32])).maintenance(
        worth_query_open::MaintenancePolicy {
            expired_records: std::num::NonZeroUsize::MIN,
            continuation: worth_query_host::TickSpan::from_millis(3).unwrap(),
            ..Default::default()
        },
    );
    let (home, _) =
        worth_query_open::HomeBuilder::<Auth>::new(RamMedia::new(&RamDisk::new()), config)
            .open()
            .unwrap();
    let session = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let mut work = worth_query_ops::OpsHome::new(&home)
        .home_work(|| {})
        .unwrap();
    assert!(work.advance(None, &|e| panic!("{e}")).unwrap().is_empty());
    let soon = (home.clock().unwrap())
        .checked_add_whole_micros(Duration::from_secs(5))
        .unwrap();
    assert!(work.wake_deadline().unwrap() > soon);
    session
        .act(Run::fresh(session.principal(), Begin {}), |d, _| {
            for name in ["login:00", "login:01", "login:02"] {
                d.write_expiring_record(
                    Ceremony {
                        challenge: text(name),
                        kind: 1,
                    },
                    soon,
                )?;
            }
            Ok(())
        })
        .and_then(Acted::executed)
        .unwrap();
    assert!(work.advance(None, &|e| panic!("{e}")).unwrap().is_empty());
    assert_eq!(work.wake_deadline(), Some(soon));
    let never = |error: &worth_query_host::Error| panic!("{error}");
    clock.advance(Duration::from_secs(5)).unwrap();
    for _ in 0..2 {
        let (job, run) = work.advance(None, &never).unwrap().pop().unwrap();
        work.complete(job, run(), &never).unwrap();
        assert!(work.advance(None, &never).unwrap().is_empty());
        assert_eq!(
            work.wake_in(home.clock().unwrap()),
            Some(Duration::from_millis(3))
        );
        clock.advance(Duration::from_millis(3)).unwrap();
    }
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .retire_expired_records(10)
            .unwrap()
            .rows_retired,
        1
    );
}

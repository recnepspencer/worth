//! A lease and its assignment share publication, but only the assignment
//! participates in branch history.

use worth_query_host::{DurabilityPolicy, ForkGrantCeiling, HomeId, SnapshotRead, MAIN};
use worth_query_ops::PinnedSnapshotOpsExt;

use super::{
    acquire_op, clock, config, office, organize, release_op, text, Office, Org, OrgHooks, OrgOp,
    Organize, RamDisk, RamMedia, HOME, TTL,
};

#[test]
fn wal_then_clean_checkpoint_preserve_the_lease_and_release_high_water() {
    let disk = RamDisk::new();
    let time = clock();
    let (admin, subject, first) = {
        let o = Office::open(&disk, time.clone());
        let first = organize(
            &o.admin,
            Organize::ops(vec![
                acquire_op(o.subject.id(), o.holder, None, TTL),
                OrgOp::SetEmployeeName {
                    employee: o.subject,
                    name: text("assigned"),
                },
            ]),
        )
        .unwrap()
        .leases[0];
        (o.admin.principal(), o.subject, first)
    };
    disk.crash();
    let open = || {
        worth_query_open::HomeBuilder::<Org>::new(RamMedia::new(&disk), config(HOME, &time))
            .provide(OrgHooks::default())
            .open()
            .unwrap()
    };
    let s = subject.id();
    {
        let (home, report) = open();
        assert!(report.replayed > 0);
        let session = home.session(admin).unwrap();
        assert_eq!(
            session.pin().and_then(|pin| pin.lease(s)).unwrap(),
            Some(first)
        );
        assert_eq!(
            session.pin().unwrap().view(subject).unwrap().name,
            text("assigned")
        );
        assert_eq!(
            worth_query_ops::OpsHome::new(&home)
                .next_lease_expiry()
                .unwrap(),
            Some(first.expires_at)
        );
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        assert_eq!(
            worth_query_ops::OpsHome::new(&home)
                .next_lease_expiry()
                .unwrap(),
            Some(first.expires_at)
        );
        organize(&session, Organize::one(release_op(s, 1))).unwrap();
        drop(session);
        home.close().unwrap();
    }
    let (home, report) = open();
    assert!(report.from_checkpoint);
    let session = home.session(admin).unwrap();
    assert!(
        session
            .pin()
            .and_then(|pin| pin.lease(s))
            .unwrap()
            .unwrap()
            .released
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .next_lease_expiry()
            .unwrap(),
        None
    );
    super::changed(organize(
        &session,
        Organize::one(acquire_op(s, admin, None, TTL)),
    ));
    let next = organize(&session, Organize::one(acquire_op(s, admin, Some(1), TTL)))
        .unwrap()
        .leases[0];
    assert_eq!((next.generation, next.revision), (2, 3));
}

#[test]
fn undo_redo_and_an_older_branch_share_the_committed_high_water() {
    let o = office();
    let s = o.subject.id();
    let other = o.admin.branches().create("before").unwrap();
    let first = organize(
        &o.admin,
        Organize::ops(vec![
            acquire_op(s, o.holder, None, TTL),
            OrgOp::SetEmployeeName {
                employee: o.subject,
                name: text("assigned"),
            },
        ]),
    )
    .unwrap()
    .leases[0];
    o.admin
        .history()
        .undo(&o.admin.branch_head().unwrap())
        .unwrap();
    assert_eq!(
        o.admin.pin().unwrap().view(o.subject).unwrap().name,
        text("unassigned")
    );
    assert_eq!(o.state(), Some(first));
    o.admin
        .history()
        .redo(&o.admin.branch_head().unwrap())
        .unwrap();
    assert_eq!(
        o.admin.pin().unwrap().view(o.subject).unwrap().name,
        text("assigned")
    );
    assert_eq!(o.state(), Some(first));
    o.admin.branches().switch(other).unwrap();
    assert_eq!(o.state(), Some(first));
    assert!(organize(&o.admin, Organize::one(release_op(s, 1))).is_err());
    o.admin.branches().switch(MAIN).unwrap();
    assert_eq!(o.state(), Some(first));
    organize(&o.admin, Organize::one(release_op(s, 1))).unwrap();
    assert!(o.state().unwrap().released);
    assert_eq!(o.acquire(Some(1)).unwrap().generation, 2);
}

#[test]
fn speculative_branches_cannot_write_and_environment_copies_are_isolated() {
    let o = office();
    let s = o.subject.id();
    let first = o.acquire(None).unwrap();
    let scratch = o
        .admin
        .branches()
        .fork(
            "scratch",
            DurabilityPolicy::MemoryOnly,
            ForkGrantCeiling::inherit_all(),
        )
        .unwrap();
    o.admin.branches().switch(scratch).unwrap();
    assert!(organize(&o.admin, Organize::one(release_op(s, 1))).is_err());
    o.admin.branches().switch(MAIN).unwrap();
    let (fork, _) = worth_query_ops::OpsHome::new(&o.home)
        .environment_fork(
            RamMedia::new(&RamDisk::new()),
            config(HomeId::from_bytes([99; 16]), &o.time),
        )
        .unwrap();
    let copy = fork.session(o.admin.principal()).unwrap();
    organize(&copy, Organize::one(release_op(s, 1))).unwrap();
    assert!(
        copy.pin()
            .and_then(|pin| pin.lease(s))
            .unwrap()
            .unwrap()
            .released
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(&fork)
            .next_lease_expiry()
            .unwrap(),
        None
    );
    assert_eq!(o.state(), Some(first));
    assert_eq!(
        worth_query_ops::OpsHome::new(&o.home)
            .next_lease_expiry()
            .unwrap(),
        Some(first.expires_at)
    );
}

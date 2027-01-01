use super::fixture::{principal, ram_home, text, Cad, CadOp, CadOps, EditCad, Part, OWNER};
use worth_query_decl::{Ability, BranchProtection, EntityRef};
use worth_query_host::{CommitId, Error, Session, MAIN};
use worth_query_ops::TransactionKind;

fn plate(maker: &Session<Cad>) -> (EntityRef<Part>, CommitId) {
    let (row, added) = maker
        .observe_publication(|session| {
            session.act(crate::suite::fixture::InsertPart {
                scope: None,
                name: crate::suite::fixture::text("plate"),
                x: 12,
                y: 0,
            })
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap();
    (row, added.commit().unwrap())
}

fn set(s: &Session<Cad>, row: EntityRef<Part>, x: i64) -> CommitId {
    s.observe_publication(|session| session.act(crate::suite::fixture::SetPartX { part: row, x }))
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap()
        .1
        .commit()
        .unwrap()
}

#[test]
fn a_disjoint_writer_invalidates_the_inspected_clearance() {
    let home = ram_home();
    let maker = home.session(principal(&home, "maker", OWNER)).unwrap();
    let writer = home.session(principal(&home, "writer", OWNER)).unwrap();
    let res = maker
        .act(EditCad {
            batch: CadOps {
                ops: vec![
                    CadOp::InsertPart {
                        scope: None,
                        name: text("width"),
                        x: 10,
                        y: 0,
                        cost: None,
                        notes: None,
                    },
                    CadOp::InsertPart {
                        scope: None,
                        name: text("position"),
                        x: 30,
                        y: 0,
                        cost: None,
                        notes: None,
                    },
                ],
            },
        })
        .unwrap();
    let [width, position] = [res.parts[0], res.parts[1]];
    let branches = maker.branches();
    let source = branches.create("move").unwrap();
    branches.switch(source).unwrap();
    let selected = set(&maker, position, 15);
    branches.switch(MAIN).unwrap();

    let review = branches
        .review(worth_query_host::ReviewTarget::CherryPick(selected))
        .unwrap();
    let sides = review
        .with_sides(0, |target, source, base| {
            Ok([
                target.view(position)?.x,
                source.view(position)?.x,
                base.view(position)?.x,
            ])
        })
        .unwrap();
    assert_eq!(sides, [30, 15, 30]);
    let clearance = review
        .with_candidate(|preview| Ok(preview.view(position)?.x - preview.view(width)?.x))
        .unwrap();
    assert_eq!(clearance, 5);
    let written = set(&writer, width, 20);
    let result = review.commit(None, None);
    assert!(
        matches!(result, Err(ref __e) if __e.code() == "REL_HEAD_MOVED"),
        "{result:?}"
    );
    let target = writer.pin().unwrap();
    assert_eq!(target.commit(), written);
    assert_eq!(
        (
            target.view(width).unwrap().x,
            target.view(position).unwrap().x
        ),
        (20, 30)
    );
}

#[test]
fn dropping_or_declining_a_pick_leaves_no_writes_and_repeating_it_is_unchanged() {
    let home = ram_home();
    let maker = home.session(principal(&home, "maker", OWNER)).unwrap();
    let branches = maker.branches();
    let source = branches.create("new part").unwrap();
    branches.switch(source).unwrap();
    let (row, selected) = plate(&maker);
    branches.switch(MAIN).unwrap();
    let before = maker.branch_head().unwrap();
    let feed = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .subscribe_transactions()
        .unwrap();
    let names = branches.list("").unwrap();
    let writes = worth_query_ops::OpsHome::new(&home).media_counters().writes;
    let stage = || {
        branches
            .review(worth_query_host::ReviewTarget::CherryPick(selected))
            .unwrap()
    };
    drop(stage());
    let declined = stage();
    let value = declined.with_candidate(|v| Ok(v.view(row)?.x)).unwrap();
    assert_eq!(value, 12);
    drop(declined);
    assert!(matches!(
        stage().with_candidate::<()>(|_| Err(worth_query_runtime::error_from_inner(worth_query_runtime::ErrorInner::NoMergeContribution))),
        Err(ref e) if e.code() == "HOST_NO_MERGE_CONTRIBUTION"));
    assert_eq!(maker.branch_head().unwrap(), before);
    assert!(!maker.pin().unwrap().exists(row).unwrap());
    assert_eq!(branches.list("").unwrap(), names);
    assert!(feed.poll().unwrap().unwrap().is_empty());
    assert_eq!(
        worth_query_ops::OpsHome::new(&home).media_counters().writes,
        writes
    );

    let first = stage();
    assert_eq!(first.with_candidate(|v| Ok(v.view(row)?.x)).unwrap(), 12);
    let worth_query_host::LandingOutcome::Landed { receipt } = first.commit(None, None).unwrap()
    else {
        panic!("expected cherry-pick to land")
    };
    let landed = receipt.commit().unwrap();
    let info = maker.history().commit_info(landed).unwrap().unwrap();
    assert_eq!(info.kind(), TransactionKind::CherryPick);
    assert_eq!(info.parents(), &[before.head()]);
    assert_eq!(info.replayed_from(), Some(selected));
    assert_eq!(feed.poll().unwrap().unwrap().len(), 1);
    let second = stage();
    let _ = second.with_candidate(|v| Ok(v.view(row)?.x)).unwrap();
    let worth_query_host::LandingOutcome::Landed { receipt: repeated } =
        second.commit(None, None).unwrap()
    else {
        panic!("expected cherry-pick replay")
    };
    assert!(!repeated.changed());
    assert_eq!(repeated.lsn(), 0);
    assert_eq!(maker.pin().unwrap().commit(), landed);
    assert!(feed.poll().unwrap().unwrap().is_empty());
}

#[test]
fn a_pick_is_bound_to_its_reader_branch_and_source_protection() {
    let home = ram_home();
    let maker = home.session(principal(&home, "maker", OWNER)).unwrap();
    let other = home.session(principal(&home, "other", OWNER)).unwrap();
    let b = maker.branches();
    let source = b.create("parts").unwrap();
    b.switch(source).unwrap();
    let (_, selected) = plate(&maker);
    b.switch(MAIN).unwrap();
    let before = maker.branch_head().unwrap();
    let inspect = || {
        let r = b
            .review(worth_query_host::ReviewTarget::CherryPick(selected))
            .unwrap();
        r.with_candidate(|_| Ok(())).unwrap();
        r
    };
    let changed =
        |e: Error| assert!(matches!(e, ref __e if __e.code() == "REL_MERGE_PLAN_CHANGED"));
    let _ = other;
    let shown = inspect();
    b.switch(source).unwrap();
    changed(shown.commit(None, None).unwrap_err());
    b.switch(MAIN).unwrap();
    let held = b
        .review(worth_query_host::ReviewTarget::CherryPick(selected))
        .unwrap();
    let shown = inspect();
    worth_query_ops::OpsHome::new(&home)
        .governance()
        .protect(source, BranchProtection::open().forbid_merge_as_source())
        .unwrap();
    changed(shown.commit(None, None).unwrap_err());
    assert!(matches!(
        held.with_candidate::<()>(|_| panic!("source lost protection clearance")),
        Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"));
    assert!(matches!(
        b.review(worth_query_host::ReviewTarget::CherryPick(selected)),
        Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized));
    assert_eq!(maker.branch_head().unwrap(), before);
}

#[test]
fn incomplete_disclosure_hides_clean_and_conflicting_picks_like_missing_commits() {
    let twin = |conflict| {
        let home = ram_home();
        let maker = home.session(principal(&home, "maker", OWNER)).unwrap();
        let limited = home
            .session(principal(
                &home,
                "limited",
                &[Ability::Read, Ability::Write],
            ))
            .unwrap();
        let (row, _) = plate(&maker);
        let b = maker.branches();
        let source = b.create("cost").unwrap();
        b.switch(source).unwrap();
        let cost = |amount| {
            maker
                .observe_publication(|session| {
                    session.act(crate::suite::fixture::SetPartCost {
                        part: row,
                        cost: amount,
                    })
                })
                .map(|(made, receipt)| (made, receipt.unwrap()))
                .unwrap()
                .1
                .commit()
                .unwrap()
        };
        let selected = cost(8);
        b.switch(MAIN).unwrap();
        if conflict {
            cost(14);
        }
        let before = maker.branch_head().unwrap();
        let result = b.review(worth_query_host::ReviewTarget::CherryPick(selected));
        if conflict {
            let mut review = result.unwrap();
            let choice = review.conflicts()[0].clone();
            let digest = review.digest().unwrap();
            assert_eq!(review.base_count(), 1);
            assert!(review.with_candidate(|_| Ok(())).is_err());
            review
                .resolve(&choice, worth_query_host::Side::Source)
                .unwrap();
            assert!(review.unresolved().unwrap().is_empty());
            assert_ne!(digest, review.digest().unwrap());
            review.with_candidate(|_| Ok(())).unwrap();
        } else {
            drop(result.unwrap());
        }
        let unknown = |s: &Session<Cad>, id| {
            let e = s
                .branches()
                .review(worth_query_host::ReviewTarget::CherryPick(id))
                .err()
                .unwrap();
            assert!(
                matches!(&e, __e if __e.code() == "REL_UNKNOWN_COMMIT"),
                "{e:?}"
            );
            format!("{:?}", e.spec())
        };
        let missing = CommitId::from_bytes([0xee; 32]);
        let hidden = unknown(&limited, selected);
        assert_eq!(hidden, unknown(&limited, missing));
        assert_eq!(hidden, unknown(&maker, missing));
        assert_eq!(maker.branch_head().unwrap(), before);
        hidden
    };
    assert_eq!(twin(false), twin(true));
}

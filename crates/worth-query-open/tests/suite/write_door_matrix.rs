//! The same public write contract for every basis, preparation and finish.
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

use super::fixture::{budget, grant, SCOPE};
use super::prepared_replay::{
    body, never, open, setup, setup_counted, stage, Create, Document, Documents, Doubled, Files,
    ReviewRevise, ReviewUpload, Revise, Upload, Verify, Vote, ISSUED, KEY,
};
use worth_query_decl::{Ability, EntityRef, Timestamp};
use worth_query_host::{
    Delivery, Error, ErrorKind, GrantTarget, Home, IdempotencyKey, Plan, Proposal, QueryCondition,
    Refused, ReviewedHead, Session, Shown, StagedBlobId, MAIN,
};
use worth_query_open::RamDisk;
use worth_query_ops::{CancellationSource, OpsHome};

type Doc = EntityRef<Document>;
type Pending = Proposal<Files, Doc, ()>;

#[derive(Clone, Copy, Debug)]
enum Finish {
    Immediate,
    Drop,
    Publish,
}

#[derive(Clone, Copy, Debug)]
struct Case {
    prepared: bool,
    reviewed: bool,
    keyed: bool,
}

fn cases() -> impl Iterator<Item = Case> {
    [false, true].into_iter().flat_map(|prepared| {
        [false, true].into_iter().flat_map(move |reviewed| {
            [false, true].into_iter().map(move |keyed| Case {
                prepared,
                reviewed,
                keyed,
            })
        })
    })
}

enum Write {
    Latest(Plan<Revise>),
    Reviewed(Plan<ReviewRevise>),
    Upload(Plan<Upload>),
    ReviewedUpload(Plan<ReviewUpload>),
}

fn condition(revision: u64) -> QueryCondition {
    QueryCondition::new(
        move || Ok(Documents { revision }),
        None,
        None,
        |page| Ok(page.rows().len() == 1),
    )
}

impl Case {
    fn plan(
        self,
        s: &Session<Files>,
        doc: Doc,
        head: &ReviewedHead,
        number: u64,
        key: IdempotencyKey,
    ) -> Write {
        match (self.prepared, self.reviewed) {
            (false, false) => {
                let plan = s.plan(Revise { doc, number }).unwrap();
                Write::Latest(if self.keyed { plan.keyed(key) } else { plan })
            }
            (true, false) => {
                let plan = s.plan(Upload { doc, number }).unwrap();
                Write::Upload(if self.keyed { plan.keyed(key) } else { plan })
            }
            (false, true) => {
                let input = ReviewRevise { doc, number };
                Write::Reviewed(if self.keyed {
                    s.plan((head, key, input)).unwrap()
                } else {
                    s.plan((head, input)).unwrap().require_query(condition(0))
                })
            }
            (true, true) => {
                let input = ReviewUpload { doc, number };
                Write::ReviewedUpload(if self.keyed {
                    s.plan((head, key, input)).unwrap()
                } else {
                    s.plan((head, input)).unwrap().require_query(condition(0))
                })
            }
        }
    }
}

impl Write {
    fn execute(
        &self,
        s: &Session<Files>,
        prepare: impl FnOnce(&Shown<Files>) -> Result<StagedBlobId, Error>,
    ) -> Result<Doc, Error> {
        match self {
            Self::Latest(p) => s.execute(p, None),
            Self::Reviewed(p) => s.execute(p, None),
            Self::Upload(p) => s.execute_prepared(p, prepare),
            Self::ReviewedUpload(p) => s.execute_prepared(p, prepare),
        }
    }
    fn stage(
        &self,
        s: &Session<Files>,
        prepare: impl FnOnce(&Shown<Files>) -> Result<StagedBlobId, Error>,
    ) -> Result<Pending, Error> {
        match self {
            Self::Latest(p) => s.with((p, None)),
            Self::Reviewed(p) => s.with((p, None)),
            Self::Upload(p) => s.with_prepared(p, prepare),
            Self::ReviewedUpload(p) => s.with_prepared(p, prepare),
        }
    }
}

fn revoke(home: &Home<Files>, target: GrantTarget, name: &[u8]) {
    home.govern(|tx| tx.revoke(target, worth_query_host::grant_named(name)))
        .unwrap();
}

#[test]
fn every_write_can_land_once_or_be_discarded_and_retried() {
    for case in cases() {
        for finish in [Finish::Immediate, Finish::Drop, Finish::Publish] {
            let disk = RamDisk::new();
            let calls = Arc::new(AtomicUsize::new(0));
            let (home, s, doc) = setup_counted(&disk, calls.clone());
            let head = s.review_position().unwrap();
            let plan = case.plan(&s, doc, &head, 3, KEY);
            let expected = if case.prepared { 26 } else { 6 };
            let before = calls.load(Ordering::SeqCst);
            let ops = OpsHome::new(&home);
            let mut tail = ops.fence_tail().unwrap();
            let (made, delivery) = s
                .observe_delivery(|s| {
                    let prepare = |shown: &Shown<Files>| {
                        assert_eq!(shown.head(), &head);
                        let ticket = stage(s, shown, doc)?;
                        // Upload custody has its own durable storage.
                        tail = ops.fence_tail()?;
                        Ok::<_, Error>(ticket)
                    };
                    if matches!(finish, Finish::Immediate) {
                        return plan.execute(s, prepare);
                    }
                    let proposal = plan.stage(s, prepare)?;
                    let (value, pending) = proposal
                        .inspect(|made, world| {
                            assert_eq!(*made, doc);
                            assert_eq!(world.view(doc)?.body.is_some(), case.prepared);
                            world.output::<Doubled>(doc)
                        })?
                        .settled()?;
                    assert_eq!(value, Some(expected), "{case:?}");
                    assert_eq!(calls.load(Ordering::SeqCst), before + 1);
                    assert_eq!(s.branch_head()?, *head.position());
                    assert_eq!(s.pin()?.output::<Doubled>(doc)?, Some(0));
                    if matches!(finish, Finish::Drop) {
                        drop(pending);
                        Ok(doc)
                    } else {
                        pending.publish()
                    }
                })
                .unwrap();
            assert_eq!(made, doc);
            assert_eq!(
                calls.load(Ordering::SeqCst),
                before + 1,
                "{case:?} {finish:?}"
            );
            if matches!(finish, Finish::Drop) {
                assert!(delivery.is_none());
                assert_eq!(s.branch_head().unwrap(), *head.position());
                assert_eq!(ops.fence_tail().unwrap(), tail);
                assert!(s.open_blob(doc, Document::BODY).unwrap().is_none());
                assert!(ops.due_effects(8).unwrap().is_empty());
                let (_, delivery) = s
                    .observe_delivery(|s| plan.execute(s, |shown| stage(s, shown, doc)))
                    .unwrap();
                assert!(matches!(delivery, Some(Delivery::Published(_))));
                continue;
            }
            let Some(Delivery::Published(original)) = delivery else {
                panic!("{case:?} {finish:?}")
            };
            assert_eq!(original.attempts(), 1);
            assert_eq!(original.head(), Some(s.branch_head().unwrap()));
            assert_eq!(original.lsn(), tail + 1);
            assert_eq!(original.lsn(), ops.fence_tail().unwrap());
            assert_eq!(
                s.pin().unwrap().output::<Doubled>(doc).unwrap(),
                Some(expected)
            );
            assert_eq!(original.effects().len(), 1);
            if !case.keyed {
                continue;
            }
            let who = s.principal();
            let (_, later) = s
                .observe_publication(|s| s.act(Create { revision: 9 }))
                .unwrap();
            assert!(later.unwrap().stamp() > original.stamp());
            drop(s);
            drop(home);
            disk.crash();
            let home = open(&disk);
            let s = home.session(who).unwrap();
            let current = s.branch_head().unwrap();
            let retry = IdempotencyKey::windowed(Timestamp::from_unix_micros(8), [42; 32]);
            let same = case.plan(&s, doc, &head, 3, retry);
            let changed = case.plan(&s, doc, &head, 4, retry);
            let (answer, staged) = s.observe_delivery(|s| same.stage(s, never)).unwrap();
            assert!(matches!(answer, Proposal::Answered(row) if row == doc));
            let (row, immediate) = s.observe_delivery(|s| same.execute(s, never)).unwrap();
            assert_eq!(row, doc);
            for delivery in [staged, immediate] {
                let Some(Delivery::Replayed(receipt)) = delivery else {
                    panic!("expected replay")
                };
                assert_eq!(receipt.stamp(), original.stamp());
                assert_eq!(receipt.issued_at(), ISSUED);
                assert_eq!(receipt.effects(), original.effects());
            }
            for err in [
                changed.stage(&s, never).err().unwrap(),
                changed.execute(&s, never).unwrap_err(),
            ] {
                assert!(matches!(
                    Refused::from(err),
                    Refused::IdempotencyConflict {}
                ));
            }
            if case.prepared {
                assert_eq!(body(&s, doc), 0_u64.to_le_bytes());
            }
            assert_eq!(OpsHome::new(&home).due_effects(8).unwrap().len(), 1);
            revoke(&home, GrantTarget::Scope(SCOPE), b"approval");
            assert_eq!(
                same.stage(&s, never).err().unwrap().category(),
                ErrorKind::Unauthorized
            );
            assert_eq!(
                same.execute(&s, never).unwrap_err().category(),
                ErrorKind::Unauthorized
            );
            assert_eq!(s.branch_head().unwrap(), current);
        }
    }
}

#[test]
fn a_live_proposal_excludes_both_its_caller_and_a_competing_session() {
    for case in cases().filter(|case| case.keyed) {
        let (home, s, doc) = setup(&RamDisk::new());
        let rival = home.session(s.principal()).unwrap();
        let plan = case.plan(&s, doc, &s.review_position().unwrap(), 3, KEY);
        let pending = plan.stage(&s, |shown| stage(&s, shown, doc)).unwrap();
        let second = std::thread::scope(|scope| {
            let other = scope.spawn(|| plan.execute(&rival, never).unwrap_err());
            assert!(matches!(
                Refused::from(plan.stage(&s, never).err().unwrap()),
                Refused::InFlight
            ));
            other.join().unwrap()
        });
        assert!(matches!(Refused::from(second), Refused::InFlight));
        drop(pending);
        plan.execute(&s, |shown| stage(&s, shown, doc)).unwrap();
    }
}

fn move_head(s: &Session<Files>, undo: bool) {
    let before = s.branch_head().unwrap();
    s.act(Create { revision: 9 }).unwrap();
    if undo {
        s.history().undo(&s.branch_head().unwrap()).unwrap();
        let now = s.branch_head().unwrap();
        assert_eq!(now.head(), before.head());
        assert_ne!(now.movement_generation(), before.movement_generation());
    }
}

#[test]
fn a_moved_head_invalidates_preparation_and_settlement_without_spending_the_key() {
    for case in cases() {
        for undo in [false, true] {
            for during_prepare in [false, true] {
                if during_prepare && !case.prepared {
                    continue;
                }
                let (_home, s, doc) = setup(&RamDisk::new());
                let plan = case.plan(&s, doc, &s.review_position().unwrap(), 3, KEY);
                let mut moved = None;
                let err = if during_prepare {
                    plan.stage(&s, |shown| {
                        let id = stage(&s, shown, doc)?;
                        move_head(&s, undo);
                        moved = Some(s.branch_head()?);
                        Ok(id)
                    })
                    .err()
                    .unwrap()
                } else {
                    let (_, pending) = plan
                        .stage(&s, |shown| stage(&s, shown, doc))
                        .unwrap()
                        .settled()
                        .unwrap();
                    move_head(&s, undo);
                    moved = Some(s.branch_head().unwrap());
                    pending.publish().unwrap_err()
                };
                assert_eq!(err.code(), "REL_HEAD_MOVED", "{case:?} undo={undo} {err:?}");
                assert_eq!(s.branch_head().unwrap(), moved.unwrap());
                assert_eq!(s.pin().unwrap().view(doc).unwrap().revision, 0);
                if case.reviewed {
                    assert_eq!(
                        plan.stage(&s, never).err().unwrap().code(),
                        "REL_HEAD_MOVED"
                    );
                }
                let fresh = case.plan(&s, doc, &s.review_position().unwrap(), 4, KEY);
                fresh.execute(&s, |shown| stage(&s, shown, doc)).unwrap();
            }
        }
    }
}

#[test]
fn publication_rechecks_approval_and_refusal_keeps_the_key_free() {
    for case in cases() {
        let (home, s, doc) = setup(&RamDisk::new());
        let head = s.review_position().unwrap();
        let plan = case.plan(&s, doc, &head, 3, KEY);
        let (_, pending) = plan
            .stage(&s, |shown| stage(&s, shown, doc))
            .unwrap()
            .settled()
            .unwrap();
        revoke(&home, GrantTarget::Scope(SCOPE), b"approval");
        let err = pending.publish().unwrap_err();
        assert!(
            err.category() == ErrorKind::Unauthorized || err.code() == "HOST_RELEASE_UNAVAILABLE",
            "{err:?}"
        );
        assert_eq!(s.branch_head().unwrap(), *head.position());
        assert_eq!(s.pin().unwrap().view(doc).unwrap().revision, 0);
        assert_eq!(
            plan.stage(&s, never).err().unwrap().category(),
            ErrorKind::Unauthorized
        );
        grant(
            &home,
            ("again", s.principal()),
            &[Ability::Approve],
            GrantTarget::Scope(SCOPE),
        );
        plan.execute(&s, |shown| stage(&s, shown, doc)).unwrap();
    }
}

#[test]
fn unkeyed_reviews_require_a_satisfied_query_on_both_paths() {
    let (_home, s, doc) = setup(&RamDisk::new());
    let head = s.review_position().unwrap();
    let ordinary = s.plan((&head, ReviewRevise { doc, number: 3 })).unwrap();
    let prepared = s.plan((&head, ReviewUpload { doc, number: 3 })).unwrap();
    for plan in [
        Write::Reviewed(ordinary.clone()),
        Write::ReviewedUpload(prepared.clone()),
    ] {
        assert_eq!(
            plan.execute(&s, never).unwrap_err().code(),
            "REL_STALE_PLAN"
        );
        assert_eq!(
            plan.stage(&s, never).err().unwrap().code(),
            "REL_STALE_PLAN"
        );
    }
    for plan in [
        Write::Reviewed(ordinary.require_query(condition(99))),
        Write::ReviewedUpload(prepared.require_query(condition(99))),
    ] {
        let upload = |shown: &Shown<Files>| stage(&s, shown, doc);
        assert_eq!(
            plan.execute(&s, upload).unwrap_err().code(),
            "REL_EXPECTATION_FAILED"
        );
        assert_eq!(
            plan.stage(&s, upload).err().unwrap().code(),
            "REL_EXPECTATION_FAILED"
        );
    }
    assert_eq!(s.branch_head().unwrap(), *head.position());
}

#[test]
fn revoked_entry_hides_a_concurrent_move_during_unkeyed_preparation() {
    for staged in [true, false] {
        let (home, s, doc) = setup(&RamDisk::new());
        let plan = s.plan(Upload { doc, number: 3 }).unwrap();
        let prepare = |shown: &Shown<Files>| {
            let ticket = stage(&s, shown, doc)?;
            move_head(&s, false);
            revoke(&home, GrantTarget::Branch(MAIN), b"owner@main");
            Ok::<_, Error>(ticket)
        };
        let err = if staged {
            s.with_prepared(&plan, prepare).err().unwrap()
        } else {
            s.execute_prepared(&plan, prepare).unwrap_err()
        };
        assert!(
            err.category() == ErrorKind::Unauthorized || err.code() == "HOST_RELEASE_UNAVAILABLE",
            "{err:?}"
        );
        assert!(err.moved_heads().is_none());
    }
}

#[test]
fn protected_preparations_and_ordinary_calls_cannot_bypass_their_door() {
    let (_home, s, doc) = setup(&RamDisk::new());
    let vote = s.plan(Vote { doc }).unwrap().keyed(KEY);
    let verify = s.plan(Verify { doc }).unwrap().keyed(KEY);
    let denied = |_: &Shown<Files>| -> Result<(), Error> { panic!("unsigned preparation") };
    let input = Upload { doc, number: 3 };
    let plan = s.plan(input.clone()).unwrap().keyed(KEY);
    for err in [
        s.execute_prepared(&vote, denied).unwrap_err(),
        s.execute_prepared(&verify, denied).unwrap_err(),
        s.with_prepared(&vote, denied).err().unwrap(),
        s.with_prepared(&verify, denied).err().unwrap(),
        s.execute(&plan, None).unwrap_err(),
        s.with((&plan, None)).err().unwrap(),
        s.act(input).unwrap_err(),
    ] {
        assert_eq!(err.code(), "HOST_UNSUPPORTED");
    }
}

#[test]
fn abandoned_preparation_and_interrupted_settlement_release_the_claim() {
    let (_home, s, doc) = setup(&RamDisk::new());
    let head = s.branch_head().unwrap();
    let plan = s.plan(Upload { doc, number: 3 }).unwrap().keyed(KEY);
    let cancelled = s.with_prepared(&plan, |_| Err(Error::unsupported("upload", "cancelled")));
    assert_eq!(cancelled.err().unwrap().code(), "HOST_UNSUPPORTED");
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(
        || s.with_prepared(&plan, never)
    ))
    .is_err());
    let stop = CancellationSource::new();
    let limited = plan
        .clone()
        .limit_settlement(budget(1 << 20, 1 << 20), stop.token());
    let error = s
        .with_prepared(&limited, |shown| {
            let ticket = stage(&s, shown, doc)?;
            stop.cancel();
            Ok::<_, Error>(ticket)
        })
        .err()
        .unwrap();
    assert!(error.interruption().is_some(), "{error:?}");
    assert_eq!(s.branch_head().unwrap(), head);
    assert!(s.open_blob(doc, Document::BODY).unwrap().is_none());
    s.with_prepared(&plan, |shown| stage(&s, shown, doc))
        .unwrap()
        .settled()
        .unwrap()
        .1
        .publish()
        .unwrap();
}

#[test]
fn deferred_publication_returns_its_own_receipt() {
    for case in cases() {
        let (home, s, doc) = setup(&RamDisk::new());
        let head = s.review_position().unwrap();
        let plan = case.plan(&s, doc, &head, 3, KEY);
        let (proposal, delivery) = s
            .observe_delivery(|s| plan.stage(s, |shown| stage(s, shown, doc)))
            .unwrap();
        let (_, pending) = proposal.settled().unwrap();
        assert!(delivery.is_none());
        let (made, delivery) = pending.publish_observed().unwrap();
        assert_eq!(made, doc);
        let current = s.branch_head().unwrap();
        assert_ne!(current, *head.position());
        let Some(Delivery::Published(receipt)) = delivery else {
            panic!("publish moved the head to {current:?} but returned no receipt for {case:?}")
        };
        assert_eq!(receipt.head(), Some(current));
        let ops = OpsHome::new(&home);
        assert_eq!(receipt.stamp().epoch(), ops.recovery_epoch());
        assert_eq!(receipt.stamp().seq().get(), ops.fence_tail().unwrap());
    }
}

#[test]
fn revoked_entry_hides_a_moved_head_for_reviews_without_a_required_ability() {
    use super::prepared_replay::ReviewEdit;
    let (home, s, doc) = setup(&RamDisk::new());
    let head = s.review_position().unwrap();
    let plan = s
        .plan((&head, ReviewEdit { doc }))
        .unwrap()
        .require_query(condition(0));
    move_head(&s, false);
    revoke(&home, GrantTarget::Branch(MAIN), b"owner@main");
    // Keep Commit so a missing write grant cannot mask an entry leak.
    let blind = worth_query_host::Grant::allow(
        worth_query_host::grant_named(b"commit-only"),
        s.principal(),
        worth_query_decl::Rights::of(&[Ability::Commit]),
        GrantTarget::Branch(MAIN),
    );
    home.govern(|tx| tx.grant(&blind)).unwrap();
    let immediate = s.execute(&plan, None).unwrap_err();
    let staged = s.with((&plan, None)).err().unwrap();
    for err in [&immediate, &staged] {
        assert_eq!(
            err.category(),
            ErrorKind::Unauthorized,
            "execute {immediate:?}, with {staged:?}"
        );
        assert!(err.moved_heads().is_none());
    }
}

#[test]
fn both_reviewed_receipt_addresses_survive_cold_reopen() {
    use worth_id::{Derivation, Domain};
    use worth_query_runtime::RuntimeHome;
    use worth_relational::{key_entities, RowKey, SystemCluster, PRESENCE};

    for query in [false, true] {
        let disk = RamDisk::new();
        let (home, s, doc) = setup(&disk);
        let who = s.principal();
        let head = s.review_position().unwrap();
        let plan = |s: &Session<Files>| {
            let input = ReviewRevise { doc, number: 3 };
            if query {
                s.plan((&head, input))
                    .unwrap()
                    .require_query(condition(0))
                    .keyed(KEY)
            } else {
                s.plan((&head, KEY, input)).unwrap()
            }
        };
        let (_, published) = s
            .observe_publication(|s| s.execute(&plan(s), None))
            .unwrap();
        let stamp = published.unwrap().stamp();
        drop(s);
        drop(home);
        disk.crash();
        let home = open(&disk);
        let s = home.session(who).unwrap();

        // Persisted address layouts on 1b0b76c5. Looking up the actual row
        // catches a coordinated change to both the writer and the replay path.
        let principal = who.to_le_bytes();
        let branch = Derivation::new(Domain::KeyedRun).fixed(&MAIN.get().to_le_bytes());
        let digest = if query {
            let raw = worth_id::derive(Domain::QueryReviewKey, &[&[42; 32], &principal, &[]]);
            branch.fixed(&raw)
        } else {
            branch.fixed(&[42; 32]).fixed(&principal)
        }
        .finish();
        let (entity, item) = key_entities(digest);
        let address = RowKey::system(SystemCluster::KeyedRuns, entity, PRESENCE).with_item(item);
        let tx = home.runtime_core().open_tx(MAIN, who.into()).unwrap();
        let row = tx.opening_root().home_rows.get(&address).unwrap().unwrap();
        assert_eq!(row.stamp(), stamp);
        drop(tx);
        let (answer, delivery) = s.observe_delivery(|s| s.execute(&plan(s), None)).unwrap();
        assert_eq!(answer, doc);
        assert!(matches!(delivery, Some(Delivery::Replayed(r)) if r.stamp() == stamp));
    }
}

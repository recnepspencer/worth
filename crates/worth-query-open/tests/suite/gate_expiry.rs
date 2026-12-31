//! A waiver already on the branch can expire even when a movement
//! changes only another row. Its deadline is exclusive.
use std::time::Duration;
use worth_query_ops::OpsReadinessExt;

use super::fixture::{clock, config_at, principal, OWNER};
use worth_query_decl::lowering::{BranchGateDecl, BranchPolicyDecl, WorthBranchPolicy, WorthGate};
use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, EntityRef, Landing, RebacPolicy, RefMove, Scope,
    ScopeRows, Timestamp, Violation, WorthBranch, WorthEntity,
};
use worth_query_host::{
    Acted, Draft, Error, PreparedPreview, Run, RunKey, Session, SnapshotRead, MAIN,
};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::GateReadiness;

#[derive(WorthEntity)]
#[worth(name = "release.waiver")]
pub struct Waiver {
    #[worth(sensitive)]
    pub expires: Timestamp,
    pub revision: i64,
}

#[worth_query_host::action(name = "release.edit", writes(Waiver))]
pub fn edit(
    d: &mut Draft<'_, Releases, Edit>,
    row: EntityRef<Waiver>,
    revision: i64,
) -> Result<(), Error> {
    d.set(row, Waiver::REVISION, revision)
}

struct Current;
impl WorthGate for Current {
    const NAME: &'static str = "release.current";
    const REASONS: &'static [&'static str] = &["commit", "merge", "forward", "revert", "rewind"];
    type Entity = Waiver;

    fn prepare_scope(_: &Landing) -> Scope<Waiver> {
        Scope::table()
    }

    fn check(
        at: &Landing,
        _: &Scope<Waiver>,
        rows: ScopeRows<'_, Waiver>,
    ) -> Result<(), Violation> {
        for row in rows.iter() {
            if at.now >= row.get(Waiver::EXPIRES)? {
                let reason = match at.movement {
                    RefMove::Commit => "commit",
                    RefMove::Merge => "merge",
                    RefMove::FastForward => "forward",
                    RefMove::Revert => "revert",
                    RefMove::Rewind => "rewind",
                };
                return Err(Violation::with_subject(reason, row.id()));
            }
        }
        Ok(())
    }
}

const CURRENT: BranchGateDecl = BranchGateDecl::of::<Current>();
pub struct Release;
impl ::worth_query_decl::__macro::WorthDeclaration for Release {
    type Kind = ::worth_query_decl::lowering::Policy;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Policy(
            <Self as ::worth_query_decl::lowering::WorthBranchPolicy>::POLICY,
        );
}
impl WorthBranchPolicy for Release {
    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new("release.policy", &[CURRENT], &[]);
}

#[derive(WorthBranch)]
#[worth(name = "main", policy = Release)]
pub struct Main;

#[worth_query_host::action(name = "release.insert_waiver", writes(Waiver))]
pub fn insert_waiver(
    d: &mut worth_query_host::Draft<'_, Releases, InsertWaiver>,
    scope: Option<u64>,
    expires: Timestamp,
    revision: i64,
) -> Result<worth_query_decl::EntityRef<Waiver>, worth_query_host::Error> {
    match scope {
        Some(s) => d
            .in_scope(worth_query_decl::ScopeKey::__from_raw_storage(s))
            .insert(Waiver { expires, revision }),
        None => d.insert(Waiver { expires, revision }),
    }
}

worth_program! {
    pub struct Releases;
    name: "release",


    declare: [Release, Main, Waiver, Edit, InsertWaiver],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

const END: Timestamp = Timestamp::from_unix_micros(1_000_001);
type Row = EntityRef<Waiver>;

fn insert(session: &Session<Releases>, expires: Timestamp) -> Row {
    session
        .act(Run::fresh(InsertWaiver {
            scope: None,
            expires,
            revision: 0,
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0
}

fn revise(
    session: &Session<Releases>,
    row: Row,
    run: Option<worth_query_host::RunKey>,
) -> Result<Acted<()>, Error> {
    let request = Run::fresh(Edit { row, revision: 1 });
    let request = match run {
        Some(key) => request.with_request_key(key),
        None => request,
    };
    session.act(request)
}

fn expired(error: Error, reason: &str, row: Row) {
    assert_eq!(
        error.gate().map(|g| g.gate()),
        Some(CURRENT.id()),
        "{error:?}"
    );
    assert_eq!(error.spec().gate_reason, Some(reason));
    assert_eq!(error.spec().gate_subject, Some(row.id()));
}

fn keyed() -> Option<worth_query_host::RunKey> {
    Some(RunKey::unbounded([7; 32]).with_request([9; 32]))
}

#[test]
fn a_preview_sealed_before_expiry_cannot_publish_at_the_deadline_or_consume_its_key() {
    let time = clock();
    let home = worth_query_open::HomeBuilder::<Releases>::new(
        RamMedia::new(&RamDisk::new()),
        config_at(time.clone()),
    )
    .open()
    .unwrap()
    .0;
    let who = principal(&home, "editor", OWNER);
    let session = home.session(who).unwrap();
    let waiver = insert(&session, END);
    let before = session.branch_head().unwrap();
    let ((), staged) = session
        .prepare_preview(
            {
                let request = Run::fresh(Edit {
                    row: waiver,
                    revision: 1,
                });
                match keyed() {
                    Some(key) => request.with_request_key(key),
                    None => request,
                }
            },
            |(), snap| {
                assert_eq!(snap.view(waiver)?.revision, 1);
                Ok(())
            },
        )
        .and_then(PreparedPreview::settled)
        .unwrap();
    time.advance(Duration::from_micros(1)).unwrap();
    assert_eq!(home.clock().unwrap(), END);
    expired(
        session.publish_preview(staged).unwrap_err(),
        "commit",
        waiver,
    );
    assert_eq!(session.branch_head().unwrap(), before);
    assert_eq!(session.pin().unwrap().view(waiver).unwrap().revision, 0);
    expired(
        revise(&session, waiver, keyed()).unwrap_err(),
        "commit",
        waiver,
    );
}

#[derive(Clone, Copy, Debug)]
enum Route {
    Commit,
    Merge,
    Forward,
    Pick,
    Revert,
    Undo,
    Redo,
}

#[test]
fn every_ref_movement_checks_even_an_unchanged_waiver_at_publication() {
    use Route::*;
    for (route, reason) in [
        (Commit, "commit"),
        (Merge, "merge"),
        (Forward, "forward"),
        (Pick, "commit"),
        (Revert, "revert"),
        (Undo, "rewind"),
        (Redo, "rewind"),
    ] {
        for late in [false, true] {
            let time = clock();
            let home = worth_query_open::HomeBuilder::<Releases>::new(
                RamMedia::new(&RamDisk::new()),
                config_at(time.clone()),
            )
            .open()
            .unwrap()
            .0;
            let session = home.session(principal(&home, "editor", OWNER)).unwrap();
            let waiver = insert(&session, END);
            let other = insert(&session, Timestamp::MAX);
            let branches = session.branches();
            let source = branches.create("topic").unwrap();
            branches.switch(source).unwrap();
            revise(&session, other, None).unwrap().executed().unwrap();
            let pick = session.pin().unwrap().commit();
            branches.switch(MAIN).unwrap();
            if matches!(route, Merge | Revert | Undo | Redo) {
                revise(&session, waiver, None).unwrap().executed().unwrap();
            }
            if matches!(route, Redo) {
                session
                    .history()
                    .undo(&session.branch_head().unwrap())
                    .unwrap();
            }
            let before = session.branch_head().unwrap();
            if late {
                time.advance(Duration::from_micros(2)).unwrap();
                assert!(home.clock().unwrap() > END);
            }
            let result = match route {
                Commit => revise(&session, other, None)
                    .and_then(Acted::executed)
                    .map(drop),
                Pick => branches.cherry_pick(pick).map(drop),
                Merge | Forward => {
                    let review = branches
                        .review(worth_query_host::ReviewTarget::Merge(source))
                        .unwrap();
                    // A table-wide gate over sensitive fields cannot disclose
                    // readiness, even when the mover reads this waiver.
                    assert_eq!(
                        review.readiness().unwrap().details().gates,
                        vec![(CURRENT.id(), GateReadiness::Unknown)]
                    );
                    branches.merge_branch(source, None, None).map(drop)
                }
                Revert => branches.revert_commit(before.head()).map(drop),
                Undo => session.history().undo(&before).map(drop),
                Redo => session.history().redo(&before).map(drop),
            };
            let after = session.branch_head().unwrap();
            if late {
                expired(result.unwrap_err(), reason, waiver);
                assert_eq!(before, after, "{route:?}");
            } else {
                result.unwrap();
                assert_ne!(before.head(), after.head(), "{route:?}");
            }
        }
    }
}

#[test]
fn an_expired_sensitive_deadline_cannot_identify_its_waiver_to_a_writer() {
    let time = clock();
    let home = worth_query_open::HomeBuilder::<Releases>::new(
        RamMedia::new(&RamDisk::new()),
        config_at(time.clone()),
    )
    .open()
    .unwrap()
    .0;
    let admin = home.session(principal(&home, "admin", OWNER)).unwrap();
    let waiver = insert(&admin, END);
    let who = principal(&home, "writer", &[Ability::Read, Ability::Write]);
    let writer = home.session(who).unwrap();
    let before = writer.branch_head().unwrap();
    let ((), staged) = writer
        .prepare_preview(
            Run::fresh(Edit {
                row: waiver,
                revision: 1,
            }),
            |(), _| Ok(()),
        )
        .and_then(PreparedPreview::settled)
        .unwrap();
    time.advance(Duration::from_micros(1)).unwrap();
    let hidden = writer.publish_preview(staged).unwrap_err();
    assert!(
        matches!(worth_query_runtime::error_inner(&hidden), worth_query_runtime::ErrorInner::Authz(cause) if matches!(**cause,
            worth_authz::Error::RowsOutOfReach { ability: Ability::Read, unreachable: 1, .. }
        )),
        "{hidden:?}"
    );
    assert_eq!(hidden.gate(), None);
    assert_eq!(hidden.spec().gate_reason, None);
    assert_eq!(hidden.spec().gate_subject, None);
    assert_eq!(writer.branch_head().unwrap(), before);
    expired(revise(&admin, waiver, None).unwrap_err(), "commit", waiver);
}

#[test]
fn cold_replay_keeps_the_accepted_receipt_and_the_durable_expiry_floor() {
    let disk = RamDisk::new();
    let time = clock();
    let home = worth_query_open::HomeBuilder::<Releases>::new(
        RamMedia::new(&disk),
        config_at(time.clone()),
    )
    .open()
    .unwrap()
    .0;
    let who = principal(&home, "owner", OWNER);
    let session = home.session(who).unwrap();
    let waiver = insert(&session, END);
    let ((), landed) = revise(&session, waiver, keyed())
        .unwrap()
        .executed()
        .unwrap();
    let head = session.branch_head().unwrap().head();
    time.advance(Duration::from_micros(2)).unwrap();
    let floor = home.clock().unwrap();
    // A durable home write carries the clock forward without moving main.
    home.govern(|tx| tx.set_principal(b"later", true)).unwrap();
    drop((session, home));
    disk.crash();
    let home =
        worth_query_open::HomeBuilder::<Releases>::new(RamMedia::new(&disk), config_at(clock()))
            .open()
            .unwrap()
            .0;
    assert_eq!(home.clock().unwrap(), floor);
    let session = home.session(who).unwrap();
    assert!(matches!(revise(&session, waiver, keyed()).unwrap(),
        Acted::Replayed { stamp, .. } if stamp == landed.stamp()));
    expired(
        session
            .history()
            .undo(&session.branch_head().unwrap())
            .unwrap_err(),
        "rewind",
        waiver,
    );
    assert_eq!(session.branch_head().unwrap().head(), head);
    assert_eq!(session.pin().unwrap().view(waiver).unwrap().revision, 1);
}

#[test]
fn inspected_revert_observes_trusted_time_again_at_submission() {
    let time = clock();
    let home = worth_query_open::HomeBuilder::<Releases>::new(
        RamMedia::new(&RamDisk::new()),
        config_at(time.clone()),
    )
    .open()
    .unwrap()
    .0;
    let session = home.session(principal(&home, "editor", OWNER)).unwrap();
    let waiver = insert(&session, END);
    revise(&session, waiver, None).unwrap().executed().unwrap();
    let before = session.branch_head().unwrap();
    let b = session.branches();
    let shown = b
        .review(worth_query_host::ReviewTarget::Revert(
            session.pin().unwrap().commit(),
        ))
        .unwrap();
    let x = shown
        .with_candidate(|v| Ok(v.view(waiver)?.revision))
        .unwrap();
    assert_eq!(x, 0);
    time.advance(Duration::from_micros(1)).unwrap();
    assert_eq!(home.clock().unwrap(), END);
    expired(shown.commit(None, None).unwrap_err(), "revert", waiver);
    assert_eq!(session.branch_head().unwrap(), before);
}

#[test]
fn an_inspected_pick_rechecks_the_commit_gate_at_the_deadline() {
    let time = clock();
    let home = worth_query_open::HomeBuilder::<Releases>::new(
        RamMedia::new(&RamDisk::new()),
        config_at(time.clone()),
    )
    .open()
    .unwrap()
    .0;
    let session = home.session(principal(&home, "editor", OWNER)).unwrap();
    let waiver = insert(&session, END);
    let b = session.branches();
    let work = b.create("work").unwrap();
    b.switch(work).unwrap();
    let selected = revise(&session, waiver, None)
        .unwrap()
        .executed()
        .unwrap()
        .1
        .commit()
        .unwrap();
    b.switch(MAIN).unwrap();
    let before = session.branch_head().unwrap();
    let shown = b
        .review(worth_query_host::ReviewTarget::CherryPick(selected))
        .unwrap();
    let revision = shown
        .with_candidate(|v| Ok(v.view(waiver)?.revision))
        .unwrap();
    assert_eq!(revision, 1);
    time.advance(Duration::from_micros(1)).unwrap();
    expired(shown.commit(None, None).unwrap_err(), "commit", waiver);
    assert_eq!(session.branch_head().unwrap(), before);
}

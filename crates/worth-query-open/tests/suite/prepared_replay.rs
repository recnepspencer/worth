//! Caller work runs only for an admitted miss and is bound to that exact head.
use super::effects_and_schedules::{intent, OpsEffect};
use super::fixture::{clock, grant, issuer, principal, Interlude, EDITOR, HOME, SCOPE, VIEWER};
use std::io::Read;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use worth_query_decl::{
    worth_program, Ability, BlobField, BranchAuthorization, EntityRef, InlineBytes, QuorumExpr,
    RebacPolicy, Timestamp, WorthEntity, WorthProducer,
};
use worth_query_host::{
    action, Delivery, Draft, Error, ErrorKind, GrantTarget, Home, IdempotencyKey, PreparedAction,
    Refused, Session, Shown, StagedBlobId,
};
use worth_query_open::{CursorKey, HomeBuilder, HomeConfig, RamDisk, RamMedia};
use worth_query_ops::OpsSessionExt;

#[derive(WorthEntity)]
#[worth(name = "files.document")]
pub struct Document {
    pub revision: u64,
    pub body: Option<BlobField<InlineBytes<256>>>,
}

#[action(name = "files.create", writes(Document))]
pub fn create(
    d: &mut Draft<'_, Files, Create>,
    revision: u64,
) -> Result<EntityRef<Document>, Error> {
    d.insert(Document {
        revision,
        body: None,
    })
}

#[action(name = "files.review_edit", writes(Document), basis = reviewed)]
pub fn review_edit(
    d: &mut Draft<'_, Files, ReviewEdit>,
    doc: EntityRef<Document>,
) -> Result<(), Error> {
    d.set(doc, Document::REVISION, 1)
}

pub struct Offset(u64);

#[action(name = "files.upload", writes(Document), effect = external, subject = doc,
    requires = Approve, with = Offset, prepared = StagedBlobId)]
pub fn upload(
    d: &mut Draft<'_, Files, Upload>,
    offset: &Offset,
    ticket: &StagedBlobId,
    doc: EntityRef<Document>,
    number: u64,
) -> Result<EntityRef<Document>, Error> {
    d.attach_blob(doc, Document::BODY, *ticket)?;
    d.set(doc, Document::REVISION, number + offset.0)?;
    d.send(&intent(number))?;
    Ok(doc)
}

#[action(name = "files.review", writes(Document), basis = reviewed,
    effect = external, prepared = StagedBlobId)]
pub fn review(
    d: &mut Draft<'_, Files, Review>,
    ticket: &StagedBlobId,
    doc: EntityRef<Document>,
    number: u64,
) -> Result<EntityRef<Document>, Error> {
    d.attach_blob(doc, Document::BODY, *ticket)?;
    d.send(&intent(number))?;
    Ok(doc)
}

#[derive(WorthProducer)]
#[worth(name = "files.doubled", subject = Document, output = u64, reads(Document::REVISION))]
pub struct Doubled;

#[worth_query_decl::listing(name="files.documents",from=Document,ability=Read,order_by(revision),select(revision))]
pub struct Documents {
    #[worth(on=revision,wire="revision")]
    pub revision: u64,
}

#[action(name = "files.revise", writes(Document), effect = external, subject = doc, requires = Approve)]
pub fn revise(
    d: &mut Draft<'_, Files, Revise>,
    doc: EntityRef<Document>,
    number: u64,
) -> Result<EntityRef<Document>, Error> {
    d.set(doc, Document::REVISION, number)?;
    d.send(&intent(number))?;
    Ok(doc)
}

#[action(name = "files.review_revise", writes(Document), effect = external, subject = doc,
    requires = Approve, basis = reviewed)]
pub fn review_revise(
    d: &mut Draft<'_, Files, ReviewRevise>,
    doc: EntityRef<Document>,
    number: u64,
) -> Result<EntityRef<Document>, Error> {
    d.set(doc, Document::REVISION, number)?;
    d.send(&intent(number))?;
    Ok(doc)
}

#[action(name = "files.review_upload", writes(Document), effect = external, subject = doc,
    requires = Approve, basis = reviewed, prepared = StagedBlobId)]
pub fn review_upload(
    d: &mut Draft<'_, Files, ReviewUpload>,
    ticket: &StagedBlobId,
    doc: EntityRef<Document>,
    number: u64,
) -> Result<EntityRef<Document>, Error> {
    d.attach_blob(doc, Document::BODY, *ticket)?;
    d.set(doc, Document::REVISION, number + 10)?;
    d.send(&intent(number))?;
    Ok(doc)
}

const TEAM: QuorumExpr = QuorumExpr::BranchGroups {
    distinct_signers: true,
    distinct_from_authors: true,
};

#[action(name = "files.vote", writes(Document), subject = doc, branch_quorum = TEAM)]
pub fn vote(d: &mut Draft<'_, Files, Vote>, doc: EntityRef<Document>) -> Result<(), Error> {
    d.set(doc, Document::REVISION, 1)
}

#[action(name = "files.verify", writes(Document), subject = doc, fresh_auth(max_age_secs = 60))]
pub fn verify(d: &mut Draft<'_, Files, Verify>, doc: EntityRef<Document>) -> Result<(), Error> {
    d.set(doc, Document::REVISION, 2)
}

macro_rules! manual_preparation {
    ($action:ty) => {
        impl PreparedAction<Files> for $action {
            type Prepared = ();
            fn apply_prepared(
                _: &mut Draft<'_, Files, Self>,
                _: Self,
                _: &(),
                _: &<Files as worth_query_decl::lowering::ProgramScope>::Resources,
            ) -> Result<(), Error> {
                panic!("unsigned prepared value reached a protected action")
            }
        }
    };
}
manual_preparation!(Vote);
manual_preparation!(Verify);

worth_program! {
    pub struct Files;
    name: "files",
    resources: [Offset],
    declare: [Document, Create, Upload, Review, Vote, Verify, OpsEffect, Documents, Doubled, ReviewEdit, ReviewRevise, ReviewUpload, Revise],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

pub(super) fn open(disk: &RamDisk) -> Home<Files> {
    open_counted(disk, Arc::default())
}

fn open_counted(disk: &RamDisk, calls: Arc<AtomicUsize>) -> Home<Files> {
    let config = HomeConfig::new(HOME, clock(), CursorKey::new([9; 32]))
        .action_issuer::<Verify, _>(issuer());
    HomeBuilder::<Files>::new(RamMedia::new(disk), config)
        .provide(Offset(10))
        .bind_producer::<Doubled>(move |reads, doc| {
            calls.fetch_add(1, Ordering::SeqCst);
            Ok(2 * reads.read_field(doc, Document::REVISION)?)
        })
        .open()
        .unwrap()
        .0
}

pub(super) fn setup(disk: &RamDisk) -> (Home<Files>, Session<Files>, EntityRef<Document>) {
    setup_counted(disk, Arc::default())
}

pub(super) fn setup_counted(
    disk: &RamDisk,
    calls: Arc<AtomicUsize>,
) -> (Home<Files>, Session<Files>, EntityRef<Document>) {
    let home = open_counted(disk, calls);
    let who = principal(&home, "owner", EDITOR);
    grant(
        &home,
        ("approval", who),
        &[Ability::Approve],
        GrantTarget::Scope(SCOPE),
    );
    let session = home.session(who).unwrap();
    let doc = session.act(Create { revision: 0 }).unwrap();
    (home, session, doc)
}

pub(super) const ISSUED: Timestamp = Timestamp::from_unix_micros(5);
pub(super) const KEY: IdempotencyKey = IdempotencyKey::windowed(ISSUED, [42; 32]);

pub(super) fn stage(
    s: &Session<Files>,
    shown: &Shown<Files>,
    doc: EntityRef<Document>,
) -> Result<StagedBlobId, Error> {
    let revision = shown.pin().view(doc)?.revision;
    let mut upload = s.upload_blob()?;
    upload.push(&revision.to_le_bytes())?;
    upload.commit()
}

pub(super) fn never(_: &Shown<Files>) -> Result<StagedBlobId, Error> {
    panic!("this request must not prepare or upload")
}

pub(super) fn body(s: &Session<Files>, doc: EntityRef<Document>) -> Vec<u8> {
    let mut bytes = Vec::new();
    s.open_blob(doc, Document::BODY)
        .unwrap()
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    bytes
}

#[test]
fn cold_replay_keeps_the_original_effects_and_never_uploads_again() {
    let disk = RamDisk::new();
    let (who, doc, token, first, second) = {
        let (_home, s, doc) = setup(&disk);
        let plan = s
            .plan(Upload { doc, number: 3 })
            .unwrap()
            .keyed(KEY)
            .receipt_context([4; 32]);
        let (_, first) = s
            .observe_delivery(|s| s.execute_prepared(&plan, |shown| stage(s, shown, doc)))
            .unwrap();
        let Some(Delivery::Published(first)) = first else {
            panic!("missing publication")
        };
        assert_eq!(body(&s, doc), 0_u64.to_le_bytes());
        let shown = s.durable_shown().unwrap();
        let token = shown.review_token().unwrap();
        let plan = s
            .plan((shown.head(), KEY, Review { doc, number: 4 }))
            .unwrap();
        let (_, second) = s
            .observe_publication(|s| {
                s.execute_prepared(&plan, |current| {
                    assert_eq!(current.head(), shown.head());
                    stage(s, current, doc)
                })
            })
            .unwrap();
        let second = second.unwrap();
        let (_, later) = s
            .observe_publication(|s| s.act(Create { revision: 7 }))
            .unwrap();
        assert!(later.unwrap().stamp() > second.stamp());
        (s.principal(), doc, token, first, second)
    };
    disk.crash();
    let home = open(&disk);
    let s = home.session(who).unwrap();
    let before = s.branch_head().unwrap();
    assert_eq!(body(&s, doc), 13_u64.to_le_bytes());
    let retry = IdempotencyKey::windowed(Timestamp::from_unix_micros(8), [42; 32]);
    let plan = s
        .plan(Upload { doc, number: 3 })
        .unwrap()
        .keyed(retry)
        .receipt_context([4; 32]);
    let head = s.decode_reviewed_head(&token).unwrap();
    let reviewed = s.plan((&head, retry, Review { doc, number: 4 })).unwrap();
    for (original, (row, delivery)) in [
        (
            first,
            s.observe_delivery(|s| s.execute_prepared(&plan, never))
                .unwrap(),
        ),
        (
            second,
            s.observe_delivery(|s| s.execute_prepared(&reviewed, never))
                .unwrap(),
        ),
    ] {
        assert_eq!(row, doc);
        let Some(Delivery::Replayed(receipt)) = delivery else {
            panic!("missing replay")
        };
        assert_eq!(receipt.stamp(), original.stamp());
        assert_eq!(receipt.issued_at(), ISSUED);
        assert_eq!(original.effects().len(), 1);
        assert_eq!(receipt.effects(), original.effects());
    }
    assert!(s
        .observe_publication(|s| s.execute_prepared(&plan, never))
        .unwrap()
        .1
        .is_none());
    let changed = s.plan((&head, KEY, Review { doc, number: 9 })).unwrap();
    for err in [
        s.execute_prepared(&changed, never).unwrap_err(),
        s.execute_prepared(&plan.receipt_context([5; 32]), never)
            .unwrap_err(),
    ] {
        assert!(matches!(
            Refused::from(err),
            Refused::IdempotencyConflict {}
        ));
    }
    let fresh = s
        .plan((
            &head,
            IdempotencyKey::unbounded([7; 32]),
            Review { doc, number: 4 },
        ))
        .unwrap();
    assert_eq!(
        s.execute_prepared(&fresh, never).unwrap_err().code(),
        "REL_HEAD_MOVED"
    );
    assert_eq!(s.branch_head().unwrap(), before);
}

#[test]
fn a_claim_excludes_reentry_and_competing_preparations() {
    let (home, s, doc) = setup(&RamDisk::new());
    let other = home.session(s.principal()).unwrap();
    let plan = s.plan(Upload { doc, number: 1 }).unwrap().keyed(KEY);
    let barrier = Interlude::default();
    let row = barrier.during(
        || {
            s.execute_prepared(&plan, |shown| {
                let err = s.execute_prepared(&plan, never).unwrap_err();
                assert!(matches!(Refused::from(err), Refused::InFlight));
                barrier.pause();
                stage(&s, shown, doc)
            })
        },
        || {
            let error = other.execute_prepared(&plan, never).unwrap_err();
            assert!(matches!(Refused::from(error), Refused::InFlight));
        },
    );
    assert_eq!(row.unwrap(), doc);
}

#[test]
fn a_move_during_preparation_never_rebases_a_keyed_or_unkeyed_write() {
    for keyed in [true, false] {
        let (_home, s, doc) = setup(&RamDisk::new());
        let plan = s.plan(Upload { doc, number: 2 }).unwrap();
        let plan = if keyed { plan.keyed(KEY) } else { plan };
        let err = s
            .execute_prepared(&plan, |shown| {
                let ticket = stage(&s, shown, doc)?;
                s.act(Create { revision: 1 })?;
                Ok::<_, Error>(ticket)
            })
            .unwrap_err();
        assert_eq!(err.code(), "REL_HEAD_MOVED");
        assert_eq!(s.pin().unwrap().view(doc).unwrap().revision, 0);
        assert!(s.open_blob(doc, Document::BODY).unwrap().is_none());
        let (_, delivery) = s
            .observe_delivery(|s| s.execute_prepared(&plan, |shown| stage(s, shown, doc)))
            .unwrap();
        assert!(matches!(delivery, Some(Delivery::Published(_))));
        assert_eq!(body(&s, doc), 0_u64.to_le_bytes());
        assert_eq!(s.pin().unwrap().view(doc).unwrap().revision, 12);
    }
}

#[test]
fn refused_or_panicking_preparation_releases_the_claim() {
    let (_home, s, doc) = setup(&RamDisk::new());
    let plan = s.plan(Upload { doc, number: 2 }).unwrap().keyed(KEY);
    let err = s
        .execute_prepared(&plan, |_| Err(Error::unsupported("upload", "cancelled")))
        .unwrap_err();
    assert_eq!(err.code(), "HOST_UNSUPPORTED");
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(
        || s.execute_prepared(&plan, never)
    ))
    .is_err());
    s.execute_prepared(&plan, |shown| stage(&s, shown, doc))
        .unwrap();
}

#[test]
fn authority_gates_preparation_publication_and_replay() {
    let (home, s, doc) = setup(&RamDisk::new());
    let plan = s.plan(Upload { doc, number: 5 }).unwrap().keyed(KEY);
    let revoke = || {
        home.govern(|tx| {
            tx.revoke(
                GrantTarget::Scope(SCOPE),
                worth_query_host::grant_named(b"approval"),
            )
        })
        .unwrap();
    };
    let err = s
        .execute_prepared(&plan, |shown| {
            let id = stage(&s, shown, doc)?;
            revoke();
            Ok::<_, Error>(id)
        })
        .unwrap_err();
    assert!(
        err.category() == ErrorKind::Unauthorized || err.code() == "HOST_RELEASE_UNAVAILABLE",
        "{err:?}"
    );
    assert_eq!(s.pin().unwrap().view(doc).unwrap().revision, 0);
    grant(
        &home,
        ("again", s.principal()),
        &[Ability::Approve],
        GrantTarget::Scope(SCOPE),
    );
    s.execute_prepared(&plan, |shown| stage(&s, shown, doc))
        .unwrap();
    home.govern(|tx| {
        tx.revoke(
            GrantTarget::Scope(SCOPE),
            worth_query_host::grant_named(b"again"),
        )
    })
    .unwrap();
    assert_eq!(
        s.execute_prepared(&plan, never).unwrap_err().category(),
        ErrorKind::Unauthorized
    );
    let reader = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let review = reader.durable_shown().unwrap();
    let plan = reader
        .plan((review.head(), KEY, Review { doc, number: 8 }))
        .unwrap();
    assert_eq!(
        reader
            .execute_prepared(&plan, never)
            .unwrap_err()
            .category(),
        ErrorKind::Unauthorized
    );
}

#[test]
fn protected_plans_and_unprepared_calls_fail_closed() {
    let (_home, s, doc) = setup(&RamDisk::new());
    let input = Upload { doc, number: 3 };
    let plan = s.plan(input.clone()).unwrap().keyed(KEY);
    let mut batch = worth_query_host::Batch::default();
    batch.push(input.clone());
    let batch_error = s.batch(batch).unwrap_err();
    assert_eq!(
        batch_error.batch_item().unwrap().1.code(),
        "HOST_UNSUPPORTED"
    );
    let vote = s.plan(Vote { doc }).unwrap().keyed(KEY);
    let verify = s.plan(Verify { doc }).unwrap().keyed(KEY);
    let denied = |_: &Shown<Files>| -> Result<(), Error> { panic!("unsigned preparation") };
    for err in [
        s.execute_prepared(&vote, denied).unwrap_err(),
        s.execute_prepared(&verify, denied).unwrap_err(),
        s.execute(&plan, None).unwrap_err(),
        s.act(input).unwrap_err(),
    ] {
        assert_eq!(err.code(), "HOST_UNSUPPORTED");
    }
    s.execute_prepared(&plan, |shown| stage(&s, shown, doc))
        .unwrap();
    assert_eq!(
        s.execute(&plan, None).unwrap_err().code(),
        "HOST_UNSUPPORTED"
    );
    assert!(matches!(s.with((&plan, None)), Err(e) if e.code() == "HOST_UNSUPPORTED"));
}

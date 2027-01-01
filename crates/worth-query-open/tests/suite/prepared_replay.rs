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

#[action(name = "files.submit", writes_from(Upload), prepared = StagedBlobId)]
pub fn submit(
    d: &mut Draft<'_, Files, Submit>,
    ticket: &StagedBlobId,
    doc: EntityRef<Document>,
) -> Result<EntityRef<Document>, Error> {
    d.subaction_prepared(Upload { doc, number: 3 }, ticket)
}

#[action(name = "files.bundle", writes_from(Submit), prepared = StagedBlobId)]
pub fn bundle(
    d: &mut Draft<'_, Files, Bundle>,
    ticket: &StagedBlobId,
    doc: EntityRef<Document>,
) -> Result<EntityRef<Document>, Error> {
    d.subaction_prepared(Submit { doc }, ticket)
}

#[derive(Debug)]
pub enum EditRefusal {
    Rejected,
    Host(Error),
}

impl From<Error> for EditRefusal {
    fn from(error: Error) -> Self {
        Self::Host(error)
    }
}

#[action(name = "files.sign", writes(Document::REVISION), subject = doc,
    requires = Approve, prepared = u64)]
pub fn sign(
    d: &mut Draft<'_, Files, Sign>,
    revision: &u64,
    doc: EntityRef<Document>,
) -> Result<(), EditRefusal> {
    d.set(doc, Document::REVISION, *revision)?;
    if *revision == 99 {
        return Err(EditRefusal::Rejected);
    }
    Ok(())
}

#[action(name = "files.try_edit", writes(Document::REVISION), writes_from(Sign),
    subject = doc, requires = Write)]
pub fn try_edit(
    d: &mut Draft<'_, Files, TryEdit>,
    doc: EntityRef<Document>,
    catch: bool,
    revision: u64,
) -> Result<(), EditRefusal> {
    d.set(doc, Document::REVISION, 1)?;
    let result = d.subaction_prepared(Sign { doc }, &revision);
    if catch {
        match result {
            Err(EditRefusal::Rejected) => assert_eq!(revision, 99),
            Err(EditRefusal::Host(err)) => assert_eq!(err.category(), ErrorKind::Unauthorized),
            Ok(()) => panic!("expected refusal"),
        }
        return Ok(());
    }
    result
}

#[action(name = "files.unprepared", writes_from(Sign))]
pub fn unprepared(
    d: &mut Draft<'_, Files, Unprepared>,
    doc: EntityRef<Document>,
) -> Result<(), EditRefusal> {
    d.subaction(Sign { doc })
}

#[derive(WorthEntity)]
#[worth(binary, name = "files.review_case")]
pub struct ReviewCase {
    pub revision: u64,
}

#[worth_query_host::read(program = Files, name = "files.revision")]
pub fn revision_of(
    r: &worth_query_host::Reads,
    doc: EntityRef<Document>,
) -> worth_query_host::Answer<ReviewCase> {
    let revision = r
        .field(doc, Document::REVISION)?
        .present()
        .ok_or_else(|| Error::not_found_entity(doc.id()))?;
    Ok(ReviewCase { revision })
}

const ONE: QuorumExpr = QuorumExpr::AtLeast {
    count: std::num::NonZeroU8::MIN,
    ability: Ability::Approve,
    distinct_from_authors: true,
};

#[action(name = "files.authorize", writes_from(Sign), subject = doc, quorum(ONE, reviewing = revision_of))]
pub fn authorize(
    d: &mut Draft<'_, Files, Authorize>,
    doc: EntityRef<Document>,
) -> Result<(), EditRefusal> {
    d.subaction_prepared(Sign { doc }, &7)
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

#[action(name = "files.confirm", writes_from(Create, Sign, TryEdit), subject = doc, fresh_auth(max_age_secs = 60))]
pub fn confirm(
    d: &mut Draft<'_, Files, Confirm>,
    doc: EntityRef<Document>,
    indirect: bool,
) -> Result<(), Error> {
    // An ordinary child may run. Catching the later refusal must discard its insert.
    d.subaction(Create { revision: 2 })?;
    let result = if indirect {
        d.subaction(TryEdit {
            doc,
            revision: 7,
            catch: false,
        })
    } else {
        d.subaction_prepared(Sign { doc }, &7)
    };
    assert!(matches!(result, Err(EditRefusal::Host(e)) if e.code() == "HOST_UNSUPPORTED"));
    Ok(())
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
    declare: [
        Document, Create, Upload, Review, Vote, Verify, OpsEffect, Documents, Doubled,
        ReviewEdit, ReviewRevise, ReviewUpload, Revise, Submit, Bundle, Sign, TryEdit,
        Unprepared, Authorize, RevisionOf, Confirm,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

pub(super) fn open(disk: &RamDisk) -> Home<Files> {
    open_counted(disk, Arc::default())
}

fn open_counted(disk: &RamDisk, calls: Arc<AtomicUsize>) -> Home<Files> {
    let config = HomeConfig::new(HOME, clock(), CursorKey::new([9; 32]))
        .action_issuer::<Verify, _>(issuer())
        .action_issuer::<Confirm, _>(issuer());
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

#[test]
fn composed_upload_uses_the_prepared_ticket() {
    let disk = RamDisk::new();
    let (who, doc, original) = {
        let (_home, s, doc) = setup(&disk);
        let plan = s.plan(Bundle { doc }).unwrap();
        let result = s.execute_prepared(&plan, |shown| stage(&s, shown, doc));
        assert_eq!(result.as_ref().map_err(Error::code), Ok(&doc));
        assert_eq!(body(&s, doc), 0_u64.to_le_bytes());
        assert_eq!(s.pin().unwrap().view(doc).unwrap().revision, 13);

        let before = s.branch_head().unwrap();
        let plan = plan.keyed(KEY);
        let preview = || {
            s.with_prepared(&plan, |shown| stage(&s, shown, doc))
                .unwrap()
                .settled()
                .unwrap()
                .1
        };
        let pending = preview();
        assert_eq!(*pending.written(), doc);
        drop(pending);
        assert_eq!(s.branch_head().unwrap(), before);
        assert_eq!(body(&s, doc), 0_u64.to_le_bytes());

        let (made, Some(Delivery::Published(receipt))) = preview().publish_observed().unwrap()
        else {
            panic!("missing composed publication")
        };
        assert_eq!(made, doc);
        assert_eq!(receipt.head(), Some(s.branch_head().unwrap()));
        assert_eq!(receipt.effects().len(), 1);
        assert_eq!(body(&s, doc), 13_u64.to_le_bytes());
        s.act(Create { revision: 77 }).unwrap();
        (s.principal(), doc, receipt)
    };
    disk.crash();
    let home = open(&disk);
    let s = home.session(who).unwrap();
    let before = s.branch_head().unwrap();
    let plan = s.plan(Bundle { doc }).unwrap().keyed(KEY);
    let (answer, delivery) = s
        .observe_delivery(|s| s.with_prepared(&plan, never))
        .unwrap();
    assert!(matches!(answer, worth_query_host::Proposal::Answered(made) if made == doc));
    let (made, retry) = s
        .observe_delivery(|s| s.execute_prepared(&plan, never))
        .unwrap();
    assert_eq!(made, doc);
    assert_eq!(retry, delivery);
    let Some(Delivery::Replayed(receipt)) = delivery else {
        panic!("missing composed replay")
    };
    assert_eq!(receipt.stamp(), original.stamp());
    assert_eq!(receipt.issued_at(), ISSUED);
    assert_eq!(receipt.effects(), original.effects());
    assert_eq!(s.branch_head().unwrap(), before);
    assert_eq!(body(&s, doc), 13_u64.to_le_bytes());
}

#[test]
fn caught_child_authority_and_domain_refusals_discard_all_writes() {
    let (home, owner, doc) = setup(&RamDisk::new());
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let before = owner.branch_head().unwrap();
    let edit = |revision, catch| TryEdit {
        doc,
        revision,
        catch,
    };
    assert!(
        matches!(editor.act(edit(2, false)), Err(EditRefusal::Host(e)) if e.category() == ErrorKind::Unauthorized)
    );
    assert!(matches!(
        owner.act(edit(99, false)),
        Err(EditRefusal::Rejected)
    ));
    for result in [
        editor.act(edit(2, true)),
        owner.act(edit(99, true)),
        owner.act(Unprepared { doc }),
    ] {
        assert!(matches!(result, Err(EditRefusal::Host(e)) if e.code() == "HOST_UNSUPPORTED"));
    }
    assert_eq!(owner.branch_head().unwrap(), before);
    assert_eq!(owner.pin().unwrap().view(doc).unwrap().revision, 0);
    owner.act(edit(2, false)).unwrap();
    assert_eq!(owner.pin().unwrap().view(doc).unwrap().revision, 2);
}

#[test]
fn approved_and_freshly_authenticated_actions_cannot_supply_prepared_values() {
    let (home, s, doc) = setup(&RamDisk::new());
    let reviewer = home
        .session(principal(
            &home,
            "reviewer",
            &[Ability::Read, Ability::Approve],
        ))
        .unwrap();
    let plan = s.plan(Authorize { doc }).unwrap();
    reviewer
        .branches()
        .approve(plan.proposal().unwrap())
        .unwrap();
    let before = s.branch_head().unwrap();
    assert!(
        matches!(s.execute(&plan, None), Err(EditRefusal::Host(e)) if e.code() == "HOST_UNSUPPORTED")
    );

    for indirect in [false, true] {
        let plan = s.plan(Confirm { doc, indirect }).unwrap();
        let proof = issuer()
            .issue(
                &7,
                s.principal(),
                plan.intent(),
                [GrantTarget::Entity(doc.id())],
            )
            .unwrap();
        assert_eq!(
            s.execute(&plan, Some(&proof)).unwrap_err().code(),
            "HOST_UNSUPPORTED"
        );
    }
    assert_eq!(s.branch_head().unwrap(), before);
    assert_eq!(s.pin().unwrap().view(doc).unwrap().revision, 0);
}

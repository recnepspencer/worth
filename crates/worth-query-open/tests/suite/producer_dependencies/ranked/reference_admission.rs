//! Required producers can obtain references from fields and implicit group keys.
use super::*;
use crate::suite::fixture::{TextKey, OWNER};
use std::collections::BTreeSet;
use worth_query_decl::{lowering::WorthEntity, Rights, WorthGroup};
use worth_query_host::{Draft, Grant, GrantTarget};
use worth_query_open::HomeBuilder;

#[derive(WorthEntity)]
#[worth(name="posting.batch", disclosed_with=Account)]
pub struct Batch {
    pub account: EntityRef<Account>,
    #[worth(weak_ref = "entries may be retired")]
    pub targets: BTreeSet<EntityRef<Entry>>,
}
#[derive(WorthProducer)]
#[worth(name="posting.count",subject=Batch,output=u64,reads(Batch::TARGETS,Entry::POSITION))]
pub struct Count;

worth_program! {
    pub struct Batches;
    name:"posting.batches",
    declare:[Account,Entry,Link,Write,Batch,Count],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn opening(account: EntityRef<Account>) -> EntityRef<Entry> {
    let key = TextKey::new("opening").encode_key().unwrap();
    EntityRef::new(worth_relational::class_child_id(
        Entry::ENTITY.table(),
        account.id(),
        key.as_bytes(),
    ))
    .unwrap()
}

#[test]
fn opaque_set_of_references_cannot_feed_a_required_producer() {
    let err = worth_query_decl::ProgramDecl::of::<Batches>().unwrap_err();
    let worth_query_decl::Error::InvalidDeclaration { item, reason } = err else {
        panic!("unexpected refusal {err:?}");
    };
    assert_eq!(item, "posting.batch");
    assert!(
        reason.contains("targets") && reason.contains("scalar entity reference"),
        "{reason}"
    );
}

#[derive(WorthEntity)]
#[worth(name="posting.line",disclosed_with=Account)]
pub struct Line {
    pub account: EntityRef<Account>,
    #[worth(weak_ref = "the original posting may be retired")]
    pub original: EntityRef<Entry>,
}
#[derive(WorthGroup)]
#[worth(name="posting.group",groups(Line by (Line::ORIGINAL)))]
pub struct ByOriginal;
#[derive(WorthProducer)]
#[worth(name="posting.active",subject=ByOriginal,output=u64,reads(Entry::POSITION))]
pub struct Active;

#[worth_query_host::action(name = "posting.line.add", writes(Line))]
pub fn add_line(
    d: &mut Draft<'_, Postings, AddLine>,
    account: EntityRef<Account>,
    original: EntityRef<Entry>,
) -> Result<(), Error> {
    d.insert(Line { account, original })?;
    Ok(())
}

#[derive(WorthEntity)]
#[worth(name="posting.regulator",scope=home)]
pub struct Regulator {
    pub code: u64,
}
#[derive(WorthEntity)]
#[worth(name = "posting.review")]
pub struct Review {
    #[worth(weak_ref = "regulator of record")]
    pub regulator: EntityRef<Regulator>,
}
#[derive(WorthProducer)]
#[worth(name="posting.reviewed",subject=Review,output=u64,reads(Review::REGULATOR))]
pub struct Reviewed;
#[worth_query_host::action(name = "posting.register", writes(Regulator))]
pub fn register(d: &mut Draft<'_, Postings, Register>) -> Result<EntityRef<Regulator>, Error> {
    d.insert(Regulator { code: 42 })
}
#[worth_query_host::action(name = "posting.retire", writes(Regulator))]
pub fn retire(
    d: &mut Draft<'_, Postings, Retire>,
    regulator: EntityRef<Regulator>,
) -> Result<(), Error> {
    d.delete(regulator)
}
#[worth_query_host::action(name = "posting.review.add", writes(Review))]
pub fn add_review(
    d: &mut Draft<'_, Postings, AddReview>,
    regulator: EntityRef<Regulator>,
) -> Result<EntityRef<Review>, Error> {
    d.insert(Review { regulator })
}
worth_program! {
    pub struct Postings;
    name:"posting.program",
    declare:[Account,Entry,Link,Write,Line,Active,AddLine,Regulator,Review,Reviewed,Register,Retire,AddReview],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}
fn postings() -> Home<Postings> {
    HomeBuilder::<Postings>::new(RamMedia::new(&RamDisk::new()), config())
        .bind_producer::<Active>(|r, group| Ok(u64::from(r.exists(group.key().0)?)))
        .bind_producer::<Reviewed>(|r, id| Ok(r.read_field(id, Review::REGULATOR)?.id().slot()))
        .open()
        .unwrap()
        .0
}

#[test]
fn group_key_cannot_disclose_or_reserve_another_accounts_future_posting() {
    let attempt = |present| {
        let home = postings();
        let owner = home.session(principal(&home, "owner", OWNER)).unwrap();
        let account = |number| {
            owner
                .act(Write::one(LedgerOp::InsertAccount { number }))
                .unwrap()
                .accounts[0]
        };
        let local = account(1);
        let other = account(2);
        let target = opening(other);
        let insert = || {
            owner
                .act(Write::one(LedgerOp::KeyedPosting { account: other }))
                .map(|out| out.entries[0])
        };
        if present {
            assert_eq!(insert().unwrap(), target);
        }
        let who = principal(&home, "supplier", EDITOR);
        let deny = Grant::deny(
            worth_query_host::grant_named(b"other account"),
            who,
            Rights::of(VIEWER),
            GrantTarget::Entity(other.id()),
        );
        home.govern(|tx| tx.grant(&deny)).unwrap();
        let writer = home.session(who).unwrap();
        let pin = writer.pin().unwrap();
        assert!(!pin.exists(target).unwrap());
        let refused = writer
            .act(AddLine {
                account: local,
                original: target,
            })
            .unwrap_err();
        assert_eq!(writer.pin().unwrap().commit(), pin.commit());
        if !present {
            assert_eq!(insert().unwrap(), target);
        }
        // The same writer can use a visible key in its own account.
        let original = writer
            .act(Write::one(LedgerOp::KeyedPosting { account: local }))
            .unwrap()
            .entries[0];
        writer
            .act(AddLine {
                account: local,
                original,
            })
            .unwrap();
        refused
    };
    let hidden = attempt(true);
    let unborn = attempt(false);
    assert_eq!(hidden.external_refusal(), unborn.external_refusal());
    assert_eq!(hidden.code(), "HOST_NOT_FOUND");
    assert_eq!(unborn.code(), "HOST_NOT_FOUND");
}

#[test]
fn producer_input_can_reference_a_home_record_from_an_earlier_commit() {
    let home = postings();
    let owner = home.session(principal(&home, "owner", OWNER)).unwrap();
    let retired = owner.act(Register {}).unwrap();
    owner.act(Retire { regulator: retired }).unwrap();
    let before = owner.pin().unwrap().commit();
    let missing = owner.act(AddReview { regulator: retired }).unwrap_err();
    assert_eq!(missing.code(), "HOST_NOT_FOUND");
    assert_eq!(owner.pin().unwrap().commit(), before);
    let regulator = owner.act(Register {}).unwrap();
    let review = owner.act(AddReview { regulator }).unwrap();
    assert_eq!(
        owner.pin().unwrap().output::<Reviewed>(review).unwrap(),
        Some(regulator.id().slot())
    );
    assert!(owner.act(Retire { regulator }).is_err());
}

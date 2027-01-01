//! Purpose-bound `Ability::Custom(_)` grants open fields guarded by that
//! capability (and answer `true` to `Session::can`), but never authorize
//! acting: they cannot replay a keyed action, enter a fresh action closure,
//! pass action step-up, record an escalated manual conflict choice, or read
//! `SignedMergeStatus::Published`.

use std::num::NonZeroU8;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use worth_query_ops::OpsRefTransactionExt;
use worth_query_ops::OpsSessionExt;

use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, EntityId, EntityRef, PurposeId, QuorumExpr,
    RebacPolicy, Rights, ScopeKey, WorthAbilities, WorthEntity,
};
use worth_query_host::{
    Acted, Draft, Error, Grant, GrantTarget, Home, Run, RunKey, Session, Side, MAIN,
};
use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia};
use worth_query_ops::{SignedMergePreparation, SignedMergeStatus};

use super::fixture::{clock, grant, issuer, principal, EDITOR, HOME, OWNER};

const PURPOSE: PurposeId = PurposeId::new(71);
const FLOOR: ScopeKey = ScopeKey::DEFAULT;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(name = "vault.abilities")]
pub enum VaultAbility {
    Approve,
    Resolve,
}

#[derive(WorthEntity)]
#[worth(name = "vault.order")]
pub struct Order {
    #[worth(manual_when = "theirs < ours", resolved_by = VaultAbility::Resolve)]
    pub price: i64,
    pub approved: bool,
}

#[derive(Clone, Default)]
pub struct VaultHooks {
    pub entered: Arc<AtomicBool>,
}

#[worth_query_host::action(
    name = "vault.approve",
    subject = order,
    writes(Order),
    requires = VaultAbility::Approve,
    with = VaultHooks
)]
pub fn approve_order(
    w: &mut Draft<'_, Vault, ApproveOrder>,
    hooks: &VaultHooks,
    order: EntityRef<Order>,
) -> Result<(), Error> {
    hooks.entered.store(true, Ordering::SeqCst);
    w.set(order, Order::APPROVED, true)
}

#[worth_query_host::action(
    name = "vault.certify",
    subject = order,
    writes(Order),
    requires = VaultAbility::Approve,
    fresh_auth(max_age_secs = 60, single_use),
    with = VaultHooks
)]
pub fn certify_order(
    _w: &mut Draft<'_, Vault, CertifyOrder>,
    hooks: &VaultHooks,
    order: EntityRef<Order>,
) -> Result<(), Error> {
    let _ = order;
    hooks.entered.store(true, Ordering::SeqCst);
    Ok(())
}

const ONE_APPROVAL: QuorumExpr = QuorumExpr::AtLeast {
    count: NonZeroU8::MIN,
    ability: Ability::Approve,
    distinct_from_authors: true,
};

#[worth_query_host::action(
    name = "vault.authorize_merge",
    subject = order,
    writes(Order),
    requires = VaultAbility::Approve,
    branch_quorum = ONE_APPROVAL
)]
pub fn authorize_merge(
    d: &mut Draft<'_, Vault, AuthorizeMerge>,
    order: EntityRef<Order>,
) -> Result<(), Error> {
    d.set(order, Order::APPROVED, true)
}

#[worth_query_host::action(name = "vault.insert_order", writes(Order))]
pub fn insert_order(
    d: &mut Draft<'_, Vault, InsertOrder>,
    scope: Option<u64>,
    price: i64,
    approved: bool,
) -> Result<EntityRef<Order>, Error> {
    match scope {
        Some(s) => d
            .in_scope(ScopeKey::__from_raw_storage(s))
            .insert(Order { price, approved }),
        None => d.insert(Order { price, approved }),
    }
}

#[worth_query_host::action(name = "vault.set_order_price", writes(Order::PRICE))]
pub fn set_order_price(
    d: &mut Draft<'_, Vault, SetOrderPrice>,
    row: EntityRef<Order>,
    value: i64,
) -> Result<(), Error> {
    d.set(row, Order::PRICE, value)
}

worth_program! {
    pub struct Vault;
    name: "vault",



    resources: [VaultHooks],
    declare: [Order, VaultAbility, ApproveOrder, CertifyOrder, AuthorizeMerge, InsertOrder, SetOrderPrice],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open_vault() -> (Home<Vault>, VaultHooks) {
    let hooks = VaultHooks::default();
    let config = HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]))
        .action_issuer::<CertifyOrder, _>(issuer());
    let home = worth_query_open::HomeBuilder::<Vault>::new(RamMedia::new(&RamDisk::new()), config)
        .provide(hooks.clone())
        .open()
        .unwrap()
        .0;
    (home, hooks)
}

fn grant_for_purpose(home: &Home<Vault>, label: &str, who: EntityId, ability: Ability) {
    let id = worth_query_host::grant_named(label.as_bytes());
    let grant = Grant::allow(id, who, Rights::of(&[ability]), GrantTarget::Scope(FLOOR))
        .for_purpose(PURPOSE);
    home.govern(|tx| tx.grant(&grant)).unwrap();
}

fn seed_order(session: &Session<Vault>, price: i64) -> worth_query_decl::EntityRef<Order> {
    session
        .act(Run::fresh(InsertOrder {
            scope: None,
            price,
            approved: false,
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0
}

#[test]
fn purpose_bound_custom_grant_cannot_replay_keyed_action_or_enter_fresh_action() {
    let (home, hooks) = open_vault();
    let who = principal(&home, "actor", EDITOR);
    let unbound_id = worth_query_host::grant_named(b"unbound-approve");
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            unbound_id,
            who,
            Rights::of(&[VaultAbility::Approve.ability()]),
            GrantTarget::Scope(FLOOR),
        ))
    })
    .unwrap();
    let session = home.session(who).unwrap();
    let order = seed_order(&session, 10);

    let keyed = || RunKey::unbounded([5; 32]).with_request([6; 32]);
    assert!(matches!(
        session
            .act(Run::fresh(ApproveOrder { order }).with_request_key(keyed()))
            .unwrap(),
        Acted::Executed(..)
    ));
    assert!(matches!(
        session
            .act(Run::fresh(ApproveOrder { order }).with_request_key(keyed()))
            .unwrap(),
        Acted::Replayed { .. }
    ));

    // Revoke unbound Approve and grant it only for PURPOSE.
    home.govern(|tx| tx.revoke(GrantTarget::Scope(FLOOR), unbound_id))
        .unwrap();
    grant_for_purpose(
        &home,
        "purpose-approve",
        who,
        VaultAbility::Approve.ability(),
    );

    let scoped = home.session(who).unwrap().with_purpose(Some(PURPOSE));
    assert!(scoped
        .can(
            VaultAbility::Approve.ability(),
            GrantTarget::Entity(order.id())
        )
        .unwrap());

    let replayed = scoped.act(Run::fresh(ApproveOrder { order }).with_request_key(keyed()));
    assert!(
        matches!(replayed, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
        "purpose-bound custom grant must not replay keyed receipt: {replayed:?}"
    );

    hooks.entered.store(false, Ordering::SeqCst);
    let fresh = scoped.act(Run::fresh(ApproveOrder { order }));
    assert!(
        matches!(fresh, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
        "purpose-bound custom grant must not admit fresh action: {fresh:?}"
    );
    assert!(
        !hooks.entered.load(Ordering::SeqCst),
        "fresh action must not execute when custom ability is only purpose-bound"
    );
}

#[test]
fn purpose_bound_custom_grant_cannot_pass_action_step_up() {
    let (home, hooks) = open_vault();
    let who = principal(&home, "certifier", EDITOR);
    let order = seed_order(&home.session(who).unwrap(), 10);
    grant_for_purpose(
        &home,
        "purpose-certify",
        who,
        VaultAbility::Approve.ability(),
    );

    let proof = issuer()
        .issue(
            &42,
            who,
            home.session(who)
                .unwrap()
                .action_intent(CertifyOrder { order })
                .unwrap(),
            [GrantTarget::Entity(order.id())],
        )
        .unwrap();
    let scoped = home.session(who).unwrap().with_purpose(Some(PURPOSE));
    hooks.entered.store(false, Ordering::SeqCst);
    let refused = scoped.act(Run::fresh(CertifyOrder { order }).with_proof(&proof));
    assert!(
        matches!(
            refused,
            Err(ref e) if matches!(e.category(), worth_query_host::ErrorKind::Unauthorized | worth_query_host::ErrorKind::StepUpRequired)
        ),
        "purpose-bound custom grant must not pass action step-up: {refused:?}"
    );
    assert!(!hooks.entered.load(Ordering::SeqCst));
}

#[test]
fn purpose_bound_custom_grant_cannot_record_escalated_manual_conflict_choice() {
    let (home, _) = open_vault();
    let rights = [EDITOR, &[Ability::Merge]].concat();
    let who = principal(&home, "merger", &rights);
    let session = home.session(who).unwrap();
    let order = seed_order(&session, 10);

    let feature = session.branches().create("price-cut").unwrap();
    session.branches().switch(feature).unwrap();
    session
        .act(Run::fresh(SetOrderPrice {
            row: order,
            value: 6,
        }))
        .and_then(Acted::executed)
        .unwrap();
    session.branches().switch(MAIN).unwrap();

    grant_for_purpose(
        &home,
        "purpose-resolve",
        who,
        VaultAbility::Resolve.ability(),
    );
    let scoped = home.session(who).unwrap().with_purpose(Some(PURPOSE));
    let review = scoped
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(feature))
        .unwrap();
    assert_eq!(
        review
            .conflicts()
            .iter()
            .filter(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
            .count(),
        1
    );
    let mut resolutions = review.clone_merge().unwrap();
    let refused = resolutions.resolve(
        review
            .conflicts()
            .iter()
            .find(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
            .unwrap(),
        Side::Source,
    );
    assert!(
        matches!(
            refused,
            Err(ref __e) if __e.code() == "AUTHZ_ROWS_OUT_OF_REACH"),
        "purpose-bound custom grant must not record escalated conflict choice: {refused:?}"
    );
}

#[test]
fn purpose_bound_custom_grant_cannot_read_signed_merge_published_status() {
    let (home, _) = open_vault();
    let publisher = principal(&home, "publisher", OWNER);
    let unbound_id = worth_query_host::grant_named(b"unbound-merge-approve");
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            unbound_id,
            publisher,
            Rights::of(&[VaultAbility::Approve.ability()]),
            GrantTarget::Scope(FLOOR),
        ))
    })
    .unwrap();
    let reviewer = principal(&home, "reviewer", &[OWNER, &[Ability::Approve]].concat());

    let pub_session = home.session(publisher).unwrap();
    let order = seed_order(&pub_session, 10);
    let source = pub_session.branches().create("release").unwrap();
    grant(
        &home,
        ("reviewer@source", reviewer),
        OWNER,
        GrantTarget::Branch(source),
    );
    pub_session.branches().switch(source).unwrap();
    pub_session
        .act(Run::fresh(SetOrderPrice {
            row: order,
            value: 12,
        }))
        .and_then(Acted::executed)
        .unwrap();
    pub_session.branches().switch(MAIN).unwrap();

    let ticket = [9; 32];
    let refs = pub_session.branches().ref_transaction().unwrap();
    let shown = refs.review(source).unwrap();
    let plan = refs
        .plan_signed_merge(&shown, ticket, AuthorizeMerge { order })
        .unwrap();
    home.session(reviewer)
        .unwrap()
        .branches()
        .approve(plan.proposal())
        .unwrap();
    let SignedMergePreparation::Staged(staged, ()) = pub_session
        .prepare_signed_merge(&plan, None, |_| Ok(()))
        .unwrap()
    else {
        panic!("expected staged signed merge");
    };
    assert!(matches!(
        pub_session.publish_signed_merge(staged).unwrap(),
        SignedMergeStatus::Published(_)
    ));

    // Revoke unbound Approve and grant it only for PURPOSE.
    home.govern(|tx| tx.revoke(GrantTarget::Scope(FLOOR), unbound_id))
        .unwrap();
    grant_for_purpose(
        &home,
        "purpose-signed-approve",
        publisher,
        VaultAbility::Approve.ability(),
    );

    let scoped = home.session(publisher).unwrap().with_purpose(Some(PURPOSE));
    let status = scoped.signed_merge_status(ticket, plan.digest()).unwrap();
    assert!(
        matches!(status, SignedMergeStatus::Withheld),
        "purpose-bound custom grant must see Withheld, got: {status:?}"
    );
}

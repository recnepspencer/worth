//! A declared branch policy governs its branches through the host: the
//! rule naming it protects `main` at open, its gate decides every commit
//! (a bypass holder's landing is recorded on the commit), its approval
//! rule holds a merge until an approver who did not author it approved
//! exactly the plan, and its manual field holds a price cut for an
//! explicit resolution by a holder of the pricing ability. A second
//! approval rule watches the item's labels, a set: any member a merge adds
//! triggers it. A session tries to land a merge and is told why it is not
//! ready yet.

use std::collections::BTreeSet;
use std::num::NonZeroU8;
use worth_query_ops::OpsReadinessExt;
use worth_query_ops::OpsSessionExt;

use worth_query_decl::lowering::{
    ApprovalRule, ApprovalTrigger, BranchGateDecl, BranchPolicyDecl, InvariantScope, Value,
    WorthBranchPolicy,
};
use worth_query_decl::{
    lowering::DisclosedField, worth_program, Ability, BoundedString, BranchAuthorization, EntityId,
    EntityRef, Landing, QuorumExpr, RebacPolicy, ScopeKey, WorthAbilities, WorthBranch,
    WorthEntity,
};
use worth_query_host::{
    Acted, BranchId, Error, GrantTarget, Home, LandingOutcome, RefusalKind, Run, Session, Side,
    SnapshotRead, MAIN,
};
use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia};
use worth_query_ops::{ApprovalProgress, GateReadiness};

use super::fixture::{clock, grant, seeded, text, HOME};

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(name = "shop.abilities")]
pub enum ShopAbility {
    Pricing,
    Override,
}

#[derive(WorthEntity)]
#[worth(name = "shop.item")]
pub struct Item {
    pub name: BoundedString<32>,
    #[worth(manual_when = "theirs < ours", resolved_by = ShopAbility::Pricing)]
    pub price: i64,
    #[worth(merge = "additive_set")]
    pub labels: BTreeSet<BoundedString<16>>,
}

#[worth_query_host::action(name = "shop.edit", writes(Item))]
pub fn stock_item(
    w: &mut worth_query_host::Draft<'_, Shop, Stock>,
    name: BoundedString<32>,
    price: i64,
) -> Result<EntityRef<Item>, Error> {
    w.insert(Item {
        name,
        price,
        labels: BTreeSet::from([text("alpha")]),
    })
}

pub type Stock = StockItem;

fn whole(_: &Landing) -> InvariantScope {
    InvariantScope::Table
}

const PRICED: BranchGateDecl =
    BranchGateDecl::expression::<Item>("shop.priced", whole, "price >= 0")
        .bypassable_by(ShopAbility::Override.id());
const REVIEWED: ApprovalRule = ApprovalRule::new(
    "shop.reviewed",
    ApprovalTrigger::Always,
    QuorumExpr::AtLeast {
        count: NonZeroU8::MIN,
        ability: Ability::Approve,
        distinct_from_authors: true,
    },
);

const LABELLED: ApprovalRule = ApprovalRule::new(
    "shop.labelled",
    ApprovalTrigger::field(Item::LABELS),
    QuorumExpr::AtLeast {
        count: NonZeroU8::MIN,
        ability: Ability::Approve,
        distinct_from_authors: true,
    },
);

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
    const POLICY: BranchPolicyDecl =
        BranchPolicyDecl::new("shop.release", &[PRICED], &[REVIEWED, LABELLED]);
}

#[derive(WorthBranch)]
#[worth(name = "main", policy = Release, forbid_direct_writes)]
pub struct Main;

/// The release policy's gate alone: a branch that asks for no approval
/// may stay open to direct writes.
pub struct Pricing;

impl ::worth_query_decl::__macro::WorthDeclaration for Pricing {
    type Kind = ::worth_query_decl::lowering::Policy;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Policy(
            <Self as ::worth_query_decl::lowering::WorthBranchPolicy>::POLICY,
        );
}
impl WorthBranchPolicy for Pricing {
    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new("shop.pricing", &[PRICED], &[]);
}

#[derive(WorthBranch)]
#[worth(name = "draft", policy = Pricing)]
pub struct Draft;

#[worth_query_host::action(name = "shop.set_item_price", writes(Item::PRICE))]
pub fn set_item_price(
    d: &mut worth_query_host::Draft<'_, Shop, SetItemPrice>,
    row: worth_query_decl::EntityRef<Item>,
    value: i64,
) -> Result<(), worth_query_host::Error> {
    d.set(row, Item::PRICE, value)
}

#[worth_query_host::action(name = "shop.set_item_labels", writes(Item::LABELS))]
pub fn set_item_labels(
    d: &mut worth_query_host::Draft<'_, Shop, SetItemLabels>,
    row: worth_query_decl::EntityRef<Item>,
    value: BTreeSet<BoundedString<16>>,
) -> Result<(), worth_query_host::Error> {
    d.set(row, Item::LABELS, value)
}

worth_program! {
    pub struct Shop;
    name: "shop",


    declare: [Release, Pricing, Main, Draft, Item, ShopAbility, Stock, SetItemPrice, SetItemLabels],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

const ROWS: GrantTarget = GrantTarget::Scope(ScopeKey::DEFAULT);
const STOCKER: &[Ability] = &[Ability::Read, Ability::Write, Ability::Merge];

fn home() -> Home<Shop> {
    let config = HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]));
    worth_query_open::HomeBuilder::<Shop>::new(RamMedia::new(&RamDisk::new()), config)
        .open()
        .expect("the shop home opens")
        .0
}

/// Registers `name` holding `rows` on the items and `main` on the main
/// branch, and opens its session.
fn member(home: &Home<Shop>, name: &str, rows: &[Ability], main: &[Ability]) -> Session<Shop> {
    let who = home
        .govern(|tx| tx.set_principal(name.as_bytes(), true))
        .unwrap()
        .0;
    grant(home, (name, who), rows, ROWS);
    grant(
        home,
        (&format!("{name}@main"), who),
        main,
        GrantTarget::Branch(MAIN),
    );
    home.session(who).unwrap()
}

fn stock(session: &Session<Shop>, name: &str, price: i64) -> Result<EntityRef<Item>, Error> {
    let acted = session.act(Run::fresh(Stock {
        name: text(name),
        price,
    }));
    acted.and_then(Acted::executed).map(|(item, _)| item)
}

fn reprice(session: &Session<Shop>, item: EntityRef<Item>, price: i64) {
    session
        .act(Run::fresh(SetItemPrice {
            row: item,
            value: price,
        }))
        .and_then(Acted::executed)
        .unwrap();
}

/// A feature branch `session` forks from main and writes with `write`;
/// the session ends back on main.
fn feature(session: &Session<Shop>, write: impl FnOnce(&Session<Shop>)) -> BranchId {
    let feature = session.branches().create("feature").unwrap();
    session.branches().switch(feature).unwrap();
    write(session);
    session.branches().switch(MAIN).unwrap();
    feature
}

fn newest_approvers(session: &Session<Shop>) -> Vec<DisclosedField> {
    let log = session.commit_log(None, 1).unwrap();
    log.records()[0].approvers().to_vec()
}

fn shown(who: EntityId) -> DisclosedField {
    DisclosedField::Value(Value::Entity(who))
}

#[test]
fn a_merge_lands_once_its_approval_rule_and_gate_are_satisfied() {
    let home = home();
    let alice = member(&home, "alice", STOCKER, STOCKER);
    let bob = member(
        &home,
        "bob",
        &[Ability::Read],
        &[Ability::Approve, Ability::Read],
    );
    let bolt = seeded(&home, || stock(&alice, "bolt", 5)).unwrap();
    // A raise is no cut: the manual price merges itself.
    let source = feature(&alice, |alice| reprice(alice, bolt, 7));
    let request = alice
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    let LandingOutcome::NotReady { review, .. } = request.commit(None, None).unwrap() else {
        panic!("no approval was recorded yet");
    };
    let readiness = review.readiness().unwrap().details();
    // A gate over the whole table is judged only by the merge itself.
    assert_eq!(readiness.gates, vec![(PRICED.id(), GateReadiness::Unknown)]);
    let waiting = ApprovalProgress {
        verdict: GateReadiness::Unknown,
        reason: Some(worth_query_ops::ReadinessReason::AccountIdentitiesHidden),
        approvers: Vec::new(),
        discarded: Vec::new(),
    };
    assert_eq!(readiness.approvals, vec![(REVIEWED.id(), waiting)]);
    bob.branches().approve(review.proposal().unwrap()).unwrap();
    let outcome = review.commit(None, None).unwrap();
    assert!(
        matches!(outcome, LandingOutcome::Landed { .. }),
        "{outcome:?}"
    );
    // Approvers are disclosed as the actor is: a sensitive field.
    assert_eq!(newest_approvers(&alice), vec![DisclosedField::Withheld]);
    let auditing = [Ability::Read, Ability::ReadSensitive];
    let auditor = member(&home, "auditor", &auditing, &auditing);
    assert_eq!(newest_approvers(&auditor)[..], [shown(bob.principal())]);
}

#[test]
fn a_gate_refuses_a_commit_unless_its_bypass_holder_lands_it_on_the_record() {
    let home = home();
    let alice = member(&home, "alice", STOCKER, STOCKER);
    let overriding = [STOCKER, &[ShopAbility::Override.ability()]].concat();
    let carol = member(&home, "carol", STOCKER, &overriding);
    let draft = alice.branches().create("draft").unwrap();
    for session in [&alice, &carol] {
        session.branches().switch(draft).unwrap();
    }
    let refused = stock(&alice, "loss leader", -1);
    assert!(
        matches!(&refused, Err(__e) if __e.code() == "REL_GATE_REFUSED"),
        "{refused:?}"
    );
    let refusal = refused.map(drop).unwrap_err();
    assert_eq!(refusal.kind(), RefusalKind::Gate);
    assert_eq!(refusal.gate().map(|g| g.gate()), Some(PRICED.id()));
    stock(&carol, "loss leader", -1).unwrap();
    let log = carol.commit_log(None, 1).unwrap();
    assert_eq!(log.records()[0].bypassed(), [PRICED.id()]);
}

#[test]
fn a_price_cut_waits_for_a_resolution_by_a_holder_of_the_pricing_ability() {
    let home = home();
    let alice = member(&home, "alice", STOCKER, STOCKER);
    let bob = member(
        &home,
        "bob",
        &[Ability::Read],
        &[Ability::Approve, Ability::Read],
    );
    let pricing = [STOCKER, &[ShopAbility::Pricing.ability()]].concat();
    let carol = member(&home, "carol", &pricing, STOCKER);
    let bolt = seeded(&home, || stock(&alice, "bolt", 5)).unwrap();
    let source = feature(&alice, |alice| reprice(alice, bolt, 3));
    let review = alice
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    assert_eq!(review.conflicts().len(), 1, "the cut escalates");
    let mut resolutions = review.clone_merge().unwrap();
    assert!(matches!(
        resolutions.resolve(review.conflicts().iter().find(|c| matches!(c, worth_query_host::Conflict::Field { .. })).unwrap(), Side::Source),
        Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized));
    assert_eq!(
        {
            let mut _r = resolutions.clone_merge().unwrap();
            _r.refresh().unwrap();
            _r
        }
        .digest()
        .unwrap(),
        review.digest().unwrap()
    );
    let authorized = carol
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    let mut resolutions = authorized.clone_merge().unwrap();
    assert!(resolutions
        .resolve(
            review
                .conflicts()
                .iter()
                .find(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
                .unwrap(),
            Side::Source
        )
        .is_err());
    resolutions
        .resolve(
            authorized
                .conflicts()
                .iter()
                .find(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
                .unwrap(),
            Side::Source,
        )
        .unwrap();
    let resolved = {
        let mut _r = resolutions.clone_merge().unwrap();
        _r.refresh().unwrap();
        _r
    };
    bob.branches()
        .approve(resolved.proposal().unwrap())
        .unwrap();
    let request = resolved;
    let refused = alice
        .branches()
        .ref_transaction()
        .unwrap()
        .land(request.clone_merge().unwrap(), None);
    assert_eq!(
        refused.unwrap_err().kind(),
        worth_query_host::RefusalKind::Stale
    );
    let outcome = request.commit(None, None).unwrap();
    assert!(
        matches!(outcome, LandingOutcome::Landed { .. }),
        "{outcome:?}"
    );
    assert_eq!(carol.pin().unwrap().row(bolt).unwrap().price, 3);
}

#[test]
fn a_label_added_beside_the_first_triggers_the_label_rule() {
    let home = home();
    let alice = member(&home, "alice", STOCKER, STOCKER);
    let bolt = seeded(&home, || stock(&alice, "bolt", 5)).unwrap();
    let labels = BTreeSet::from([text("alpha"), text("zeta")]);
    let source = feature(&alice, |alice| {
        alice
            .act(Run::fresh(SetItemLabels {
                row: bolt,
                value: labels.clone(),
            }))
            .and_then(Acted::executed)
            .unwrap();
    });
    let request = alice
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    let LandingOutcome::NotReady { review, .. } = request.commit(None, None).unwrap() else {
        panic!("no approval was recorded yet");
    };
    let rules: Vec<_> = (review.readiness().unwrap().details().approvals.iter())
        .map(|(rule, _)| *rule)
        .collect();
    assert_eq!(rules, vec![REVIEWED.id(), LABELLED.id()]);
}

#[test]
fn revert_resolution_rechecks_pricing_at_choice_and_seal() {
    use worth_query_decl::BranchProtection;
    use worth_query_host::Side;
    let home = home();
    let rights = [STOCKER, &[Ability::ReadSensitive]].concat();
    let s = member(&home, "author", &rights, &rights);
    worth_query_ops::OpsHome::new(&home)
        .governance()
        .protect(MAIN, BranchProtection::open())
        .unwrap();
    let row = stock(&s, "bolt", 2).unwrap();
    reprice(&s, row, 3);
    let id = s.pin().unwrap().commit();
    reprice(&s, row, 4);
    let b = s.branches();
    let resolve = || {
        let mut r = b.review(worth_query_host::ReviewTarget::Revert(id))?;
        let c = r
            .conflicts()
            .iter()
            .find(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
            .unwrap()
            .clone();
        r.resolve(&c, Side::Source)?;
        Ok::<_, Error>(r)
    };
    assert!(
        matches!(resolve(), Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized)
    );
    let give = || {
        grant(
            &home,
            ("price", s.principal()),
            &[ShopAbility::Pricing.ability()],
            ROWS,
        )
    };
    give();
    let chosen = resolve().unwrap();
    home.govern(|tx| tx.revoke(ROWS, worth_query_host::grant_named(b"price")))
        .unwrap();
    assert!(chosen.with_candidate(|_| Ok(())).is_err());
    give();
    let shown = resolve().unwrap();
    shown.with_candidate(|_| Ok(())).unwrap();
    home.govern(|tx| tx.revoke(ROWS, worth_query_host::grant_named(b"price")))
        .unwrap();
    let before = s.branch_head().unwrap();
    assert!(shown.commit(None, None).is_err());
    assert_eq!(s.branch_head().unwrap(), before);
}

mod initial_sharing;

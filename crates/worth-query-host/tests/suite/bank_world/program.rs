//! The bank program the world runs: customers and their accounts kept in
//! one partition per bank, a clearing hub every bank may name, and an
//! identifiable guarantee a customer gives on an account. Every account
//! field declares how it merges, so two tellers' concurrent edits land
//! field by field.

use std::collections::BTreeSet;

use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, ChangedKey, Counter, Decimal, EntityRef,
    FormulaField, RebacPolicy, Scope, ScopeRows, SecretField, Violation, WorthAction,
    WorthBinaryValue, WorthInvariant, WorthManagedIndex, WorthProducer, WorthProjection,
    WorthQuery, WorthSchema,
};
use worth_query_decl::{Action, Declares};
use worth_query_host::{
    Ability, Acted, BranchId, Draft, EntityId, Error, GrantTarget, Home, HomeConfig, MergeReview,
    RamDisk, RamMedia, Run, ScopeKey, Session, MAIN,
};

use super::super::fixture::{clock, grant, text, HOME};

#[derive(WorthSchema)]
#[worth(entity = "bank.customer")]
pub struct Customer {
    pub name: BoundedString<32>,
}

/// A clearing house every bank's accounts may settle through.
#[derive(WorthSchema)]
#[worth(entity = "bank.hub")]
pub struct ClearingHub {
    pub code: BoundedString<8>,
}

#[derive(WorthSchema)]
#[worth(entity = "bank.account", partition_isolated, unique(ssn))]
pub struct Account {
    #[worth(weak_ref = "customer of record when the account was opened")]
    pub owner: EntityRef<Customer>,
    #[worth(cross_partition)]
    #[worth(weak_ref = "hub assigned at account opening")]
    pub clearing_hub: EntityRef<ClearingHub>,
    #[worth(merge = "lww")]
    pub label: BoundedString<32>,
    /// The region whose liquidity the account counts toward.
    pub region: BoundedString<8>,
    pub balance: Counter,
    #[worth(manual_when = "theirs < ours")]
    pub credit_limit: i64,
    #[worth(merge = "additive_set")]
    pub tags: BTreeSet<BoundedString<16>>,
    /// Who may sign for the account: customers of its own bank.
    #[worth(merge = "additive_set")]
    #[worth(weak_ref = "signatory history survives customer removal")]
    pub signers: BTreeSet<EntityRef<Customer>>,
    #[worth(sensitive)]
    pub tax_id: BoundedString<16>,
    /// Set only once the customer supplies it, one account per number, and
    /// never shown to a clerk.
    #[worth(sensitive)]
    pub ssn: Option<BoundedString<16>>,
    /// Sealed once the customer chooses one; only its holder reveals it.
    pub pin: Option<SecretField<BoundedString<16>>>,
    #[worth(merge = "prefer_richer")]
    pub note: Option<BoundedString<64>>,
    /// The rate its sub-accounts accrue interest at.
    pub rate: Decimal,
    /// What remains to draw: the commit computes it, and no write sets it.
    #[worth(derived = "credit_limit - balance")]
    pub available_credit: i64,
    /// A fee the bank's staff write as a formula over the account.
    pub fee: FormulaField<Decimal>,
    #[worth(sensitive)]
    pub collateral: Option<worth_query_decl::BlobField<super::super::fixture::Drawing>>,
}

/// A sub-account rolling up into its parent account, disclosed exactly
/// with it: whoever sees the account sees its sub-accounts, and no one
/// else does.
#[derive(WorthSchema)]
#[worth(entity = "bank.sub_account", disclosed_with = Account)]
pub struct SubAccount {
    pub parent: EntityRef<Account>,
    pub principal: Decimal,
    /// The interest due at the account's rate, to the cent: an edit that
    /// moves it by less than half a cent stops at this field.
    #[worth(derived = "quantize(principal * parent.rate, 2, Rounding::NearestEven)")]
    pub interest: Decimal,
}

#[derive(WorthSchema)]
#[worth(entity="bank.allocation", disclosed_with=Account)]
pub struct Allocation {
    pub account: EntityRef<Account>,
    pub pocket: i64,
    pub usd_cents: i64,
    pub memo_code: i64,
}

#[derive(worth_query_decl::WorthGroup)]
#[worth(group="bank.by_pocket.group",groups(Allocation by (Allocation::POCKET)))]
pub struct Pockets;

#[derive(worth_query_decl::WorthReduction)]
#[worth(reduction="bank.by_pocket", group=Pockets,leaf(Allocation::USD_CENTS),summary=worth_query_decl::ExactSum<i64>)]
pub struct ByPocket;

/// A regulator every branch shares.
#[derive(WorthSchema)]
#[worth(entity = "bank.regulator", scope = home)]
pub struct Regulator {
    pub code: i64,
}

/// A risk assessment staff write as formulas over a sensitive score, each
/// formula as sensitive as the score it may read.
#[derive(WorthSchema)]
#[worth(entity = "bank.assessment")]
pub struct Assessment {
    #[worth(weak_ref = "assessment provenance")]
    pub regulator: Option<EntityRef<Regulator>>,
    pub base: i64,
    #[worth(sensitive)]
    pub score: i64,
    #[worth(sensitive)]
    pub probe: FormulaField<i64>,
    #[worth(sensitive)]
    pub hidden: FormulaField<i64>,
}

/// A customer's guarantee on an account, up to `cap`: an edge with an id,
/// so it is rewired and its cap edited in place. A customer guarantees one
/// account at most.
#[derive(WorthSchema)]
#[worth(
    relation = "bank.guarantees",
    from = Customer,
    to = Account,
    max_out = 1,
    identifiable
)]
pub struct Guarantees {
    pub cap: i64,
}

#[derive(WorthManagedIndex)]
#[worth(index = "bank.by_credit_limit", on = Account, ordered(credit_limit))]
pub struct ByCreditLimit;

#[derive(WorthManagedIndex)]
#[worth(index = "bank.credit_alias", on = Account, ordered(credit_limit))]
pub struct CreditAlias;

#[derive(worth_query_decl::WorthGroup)]
#[worth(group="bank.by_memo.group",groups(Allocation by (Allocation::MEMO_CODE)))]
pub struct Memos;

#[derive(worth_query_decl::WorthReduction)]
#[worth(reduction="bank.by_memo", group=Memos,leaf(Allocation::USD_CENTS),summary=worth_query_decl::ExactSum<i64>)]
pub struct ByMemo;

/// No account's credit limit is negative; a refusal names the field.
pub struct CreditFloor;

impl WorthInvariant for CreditFloor {
    const NAME: &'static str = "bank.credit_floor";
    type Entity = Account;

    fn prepare_scope(changed: ChangedKey<'_, Account>) -> Scope<Account> {
        Scope::row(changed.entity())
    }

    fn check(_: &Scope<Account>, rows: ScopeRows<'_, Account>) -> Result<(), Violation> {
        for row in rows.iter() {
            if row.get(Account::CREDIT_LIMIT)? < 0 {
                let violation = Violation::new("a credit limit is negative");
                return Err(violation.witness(Account::CREDIT_LIMIT));
            }
        }
        Ok(())
    }
}

/// What a statement shows: never the tax id or the note.
#[derive(Debug, Eq, PartialEq, WorthProjection)]
#[worth(of = Account)]
pub struct AccountSummary {
    pub label: BoundedString<32>,
    pub balance: Counter,
}

/// The accounts' dashboard: each label, balance and the credit derived
/// from it.
#[derive(WorthQuery)]
#[worth(query = "bank.dashboard", from = Account, public, order_by(label),
        select(label, balance, available_credit), limit = 20)]
pub struct Dashboard;

/// Every account by label, and nothing else of it.
#[derive(WorthQuery)]
#[worth(query = "bank.accounts", from = Account, public, order_by(label), select(label))]
pub struct Accounts;

/// A teller opens, edits and closes anything at the bank.
#[derive(WorthAction)]
#[worth(
    action = "bank.teller",
    writes(
        Customer,
        ClearingHub,
        Account,
        SubAccount,
        Allocation,
        Regulator,
        Assessment,
        Guarantees
    )
)]
pub struct Teller {}

#[derive(WorthAction)]
#[worth(action = "bank.reserve", writes(Allocation), effect = external)]
pub struct Reserve {}

const REVIEW: worth_query_decl::QuorumExpr = worth_query_decl::QuorumExpr::AtLeast {
    count: std::num::NonZeroU8::MIN,
    ability: Ability::Merge,
    distinct_from_authors: true,
};

#[derive(WorthSchema)]
#[worth(entity = "bank.price")]
pub struct Price {
    cents: i64,
}

#[derive(WorthProducer)]
#[worth(producer = "bank.price_of", case = Price, required, evaluation = fresh, reads(Allocation::USD_CENTS))]
pub struct PriceOf;

pub fn pricing<P>(builder: worth_query_host::HomeBuilder<P>) -> worth_query_host::HomeBuilder<P>
where
    P: worth_query_decl::WorthProgram
        + Declares<Action, Reprice>
        + Declares<worth_query_decl::Entity, Allocation>
        + Declares<worth_query_decl::Entity, Account>
        + Declares<worth_query_decl::Producer, Headroom>
        + Declares<worth_query_decl::Producer, HeadroomAnyField>
        + Declares<worth_query_decl::Producer, Overreach>,
{
    let builder = builder
        .recipe::<Headroom>(headroom)
        .recipe::<HeadroomAnyField>(headroom)
        .recipe::<Overreach>(|reads, beyond| {
            match beyond {
                Beyond::Label(account) => drop(reads.field(*account, Account::LABEL)?),
                Beyond::Whole(account) => drop(reads.view(*account)?),
            }
            Ok(0)
        });
    builder.approval_case::<Reprice>(|reads, id, _| {
        let cents = reads
            .field(EntityRef::new(id)?, Allocation::USD_CENTS)?
            .present()
            .ok_or(Error::NotFound(id))?;
        Ok(reads.case(Price { cents }))
    })
}

#[derive(WorthAction, Clone, Copy)]
#[worth(action = "bank.reprice", writes(Allocation::USD_CENTS), quorum = REVIEW, approves = PriceOf)]
pub struct Reprice {
    pub cents: i64,
}

/// Renames an account and annotates it, and writes nothing else.
#[derive(WorthAction)]
#[worth(action = "bank.relabel", writes(Account::LABEL, Account::NOTE))]
pub struct Relabel {}

/// A draw against a guarantee edits only the balance and the edge's cap.
#[derive(WorthAction)]
#[worth(action = "bank.draw", writes(Account::BALANCE, Guarantees::CAP))]
pub struct Draw {}

/// An account's headroom, memoized over its balance and credit limit
/// alone: an edit of any other field never moves it.
#[derive(WorthProducer)]
#[worth(producer = "bank.headroom", evaluation = fresh, question = EntityRef<Account>, output = i64, memo(Account::BALANCE, Account::CREDIT_LIMIT), reads(Account::{BALANCE, CREDIT_LIMIT}))]
pub struct Headroom;

/// The same headroom with no field footprint: any edit of an account it
/// reads moves it.
#[derive(WorthProducer)]
#[worth(producer = "bank.headroom_any", evaluation = fresh, question = EntityRef<Account>, output = i64, reads(Account::{BALANCE, CREDIT_LIMIT, LABEL}))]
pub struct HeadroomAnyField;

/// An account's headroom as its reader is disclosed it, one field at a time.
fn headroom<P: Declares<worth_query_decl::Entity, Account>, W>(
    reads: &worth_query_host::Confined<'_, P, W>,
    account: &EntityRef<Account>,
) -> Result<i64, worth_query_host::Demanded<worth_query_decl::NoRefusal>> {
    let limit = reads.field(*account, Account::CREDIT_LIMIT)?.present();
    let balance = reads.field(*account, Account::BALANCE)?.present();
    Ok(limit.unwrap_or(0) - balance.map_or(0, |balance| balance.total()))
}

/// Which read beyond a headroom's fields is tried.
#[derive(Clone, WorthBinaryValue)]
#[worth(namespace = "bank.beyond")]
#[repr(u8)]
pub enum Beyond {
    Label(EntityRef<Account>) = 1,
    Whole(EntityRef<Account>) = 2,
}

impl worth_query_decl::WorthQuestion for Beyond {}

/// Reads what the same footprint does not hold.
#[derive(WorthProducer)]
#[worth(producer = "bank.overreach", evaluation = fresh, question = Beyond, output = i64, memo(Account::BALANCE, Account::CREDIT_LIMIT), reads(Account::{BALANCE, CREDIT_LIMIT}))]
pub struct Overreach;

worth_program! {
    pub struct Bank;
    name: "bank",
    version: 1,
    entities: [Customer, ClearingHub, Account, SubAccount, Allocation, Regulator, Assessment],
    relations: [Guarantees],
    indexes: [ByCreditLimit, CreditAlias],
    reductions: [ByPocket, ByMemo],
    queries: [Dashboard, Accounts],
    rules: [CreditFloor],
    actions: [Teller, Relabel, Draw, Reprice, Reserve],
    producers: [Headroom, HeadroomAnyField, Overreach],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// Each bank's partition, and the clearing hub's own.
pub const NORTH: ScopeKey = ScopeKey::__from_raw_storage(10);
pub const SOUTH: ScopeKey = ScopeKey::__from_raw_storage(11);
pub const HUB: ScopeKey = ScopeKey::__from_raw_storage(12);

/// A teller reads every field, a customer's sealed PIN included.
pub const TELLER: &[Ability] = &[
    Ability::Read,
    Ability::ReadSensitive,
    Ability::Reveal,
    Ability::Write,
    Ability::Merge,
];
/// A clerk reads accounts but never their sensitive fields.
pub const CLERK: &[Ability] = &[Ability::Read];

pub fn home() -> Home<Bank> {
    let config = HomeConfig::new(HOME, clock(), worth_query_host::CursorKey::new([7; 32]))
        .birth_key(crate::suite::fixture::paired_key());
    pricing(Home::<Bank>::builder(
        RamMedia::new(&RamDisk::new()),
        config,
    ))
    .open()
    .expect("the bank home opens")
    .0
}

/// Registers `name` holding `rights` on every partition and on `main`.
pub fn member(home: &Home<Bank>, name: &str, rights: &[Ability]) -> Session<Bank> {
    let who: EntityId = (home.governance())
        .register_principal(name.as_bytes())
        .unwrap();
    for scope in [NORTH, SOUTH, HUB] {
        let label = format!("{name}@{}", scope.get());
        grant(home, (&label, who), rights, GrantTarget::Scope(scope));
    }
    let main = GrantTarget::Branch(MAIN);
    grant(home, (&format!("{name}@main"), who), rights, main);
    home.session(who).unwrap()
}

pub fn account(owner: EntityRef<Customer>, hub: EntityRef<ClearingHub>, label: &str) -> Account {
    Account {
        owner,
        clearing_hub: hub,
        label: text(label),
        region: text("north"),
        balance: Counter::new(100),
        credit_limit: 500,
        tags: BTreeSet::from([text("retail")]),
        signers: BTreeSet::from([owner]),
        tax_id: text("TX-1"),
        ssn: None,
        pin: None,
        collateral: None,
        note: None,
        rate: decimal("0.05"),
        available_credit: 0,
        fee: FormulaField::new(r#"=decimal("0")"#),
    }
}

pub fn decimal(text: &str) -> Decimal {
    text.parse().expect("a decimal literal")
}

/// One bank's opening rows: a customer and their account in `scope`,
/// settling through `hub`.
pub struct Opened {
    pub customer: EntityRef<Customer>,
    pub account: EntityRef<Account>,
}

/// The clearing hub, opened in its own partition.
pub fn open_hub(teller: &Session<Bank>) -> EntityRef<ClearingHub> {
    act::<Teller, _>(teller, |w| {
        w.in_scope(HUB);
        w.insert(ClearingHub { code: text("CHX") })
    })
    .unwrap()
}

/// A customer and their account, both in partition `scope`.
pub fn open_account(
    teller: &Session<Bank>,
    scope: ScopeKey,
    hub: EntityRef<ClearingHub>,
    label: &str,
) -> Opened {
    act::<Teller, _>(teller, |w| {
        w.in_scope(scope);
        let customer = w.insert(Customer { name: text(label) })?;
        let account = w.insert(account(customer, hub, label))?;
        Ok(Opened { customer, account })
    })
    .unwrap()
}

/// Runs action `A` once as the session's own principal and commits it.
pub fn act<A: WorthAction<Basis = worth_query_decl::Latest>, R>(
    session: &Session<Bank>,
    write: impl FnMut(&mut Draft<'_, Bank, A>) -> Result<R, Error>,
) -> Result<R, Error>
where
    Bank: Declares<Action, A>,
{
    (session.act::<A, _>(Run::Fresh, session.principal(), None, write))
        .and_then(Acted::executed)
        .map(|(answer, _)| answer)
}

/// Writes `theirs` as a teller on a fork of `main` and then `ours` on
/// `main`, and leaves the session on `main` with the fork's review.
pub fn diverge(
    teller: &Session<Bank>,
    theirs: impl FnMut(&mut Draft<'_, Bank, Teller>) -> Result<(), Error>,
    ours: impl FnMut(&mut Draft<'_, Bank, Teller>) -> Result<(), Error>,
) -> (BranchId, MergeReview<Bank>) {
    let fork = teller.branches().create("fork").unwrap();
    teller.branches().switch(fork).unwrap();
    act::<Teller, _>(teller, theirs).unwrap();
    teller.branches().switch(MAIN).unwrap();
    act::<Teller, _>(teller, ours).unwrap();
    let review = teller.branches().review(fork);
    (fork, review.unwrap())
}

/// Land the reviewed plan on the teller's branch.
pub fn merge(
    teller: &Session<Bank>,
    fork: BranchId,
    review: Option<&worth_query_host::MergeReview<Bank>>,
) {
    let branches = teller.branches();
    let review = review
        .cloned()
        .unwrap_or_else(|| branches.review(fork).unwrap());
    assert_eq!(review.source().unwrap(), fork);
    branches
        .ref_transaction()
        .unwrap()
        .land(review, None)
        .unwrap();
}

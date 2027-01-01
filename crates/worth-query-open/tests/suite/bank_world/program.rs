//! The bank program the world runs: customers and their accounts kept in
//! one partition per bank, a clearing hub every bank may name, and an
//! identifiable guarantee a customer gives on an account. Every account
//! field declares how it merges, so two tellers' concurrent edits land
//! field by field.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use worth_query_host::SnapshotRead;

use worth_query_decl::lowering::{
    Action, ChangedKey, Declares, RelationId, WorthAction, WorthInvariant,
};
use worth_query_decl::FormulaField;
use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, Counter, Decimal, EntityId,
    EntityRef, InlineBytes, RebacPolicy, Scope, ScopeKey, ScopeRows, SecretField, Violation,
    WorthAction, WorthBinaryValue, WorthEntity, WorthIndex, WorthProjection, WorthQuery,
};
use worth_query_host::{
    BranchId, ConflictReview, Draft, Error, GrantTarget, Home, KmsScope, Session, TickSpan, MAIN,
};
use worth_query_open::{HomeConfig, LocalKmsProvider, RamDisk, RamMedia};
use worth_query_ops::{MissedTicks, OpsDraftAdvancedExt, OpsDraftExt, Temporal};

use super::super::fixture::{clock, grant, text, TextKey, HOME};

#[derive(WorthEntity)]
#[worth(name = "bank.customer", keyed = TextKey)]
pub struct Customer {
    pub name: BoundedString<32>,
}

/// A clearing house every bank's accounts may settle through.
#[derive(WorthEntity)]
#[worth(name = "bank.hub")]
pub struct ClearingHub {
    pub code: BoundedString<8>,
}

#[derive(WorthEntity)]
#[worth(name = "bank.account", partition_isolated, unique(ssn), keyed = TextKey)]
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
#[derive(WorthEntity)]
#[worth(name = "bank.sub_account", disclosed_with = Account, keyed = TextKey)]
pub struct SubAccount {
    pub parent: EntityRef<Account>,
    pub principal: Decimal,
    /// The interest due at the account's rate, to the cent: an edit that
    /// moves it by less than half a cent stops at this field.
    #[worth(derived = "quantize(principal * parent.rate, 2, Rounding::NearestEven)")]
    pub interest: Decimal,
}

#[derive(WorthEntity)]
#[worth(name="bank.allocation", disclosed_with=Account)]
pub struct Allocation {
    pub account: EntityRef<Account>,
    pub pocket: i64,
    pub usd_cents: i64,
    pub memo_code: i64,
}

#[derive(worth_query_decl::WorthGroup)]
#[worth(name="bank.by_pocket.group",groups(Allocation by (Allocation::POCKET)))]
pub struct Pockets;

#[derive(worth_query_decl::WorthReduction)]
#[worth(name="bank.by_pocket", group=Pockets,leaf(Allocation::USD_CENTS),summary=worth_query_decl::ExactSum<i64>)]
pub struct ByPocket;

/// A regulator every branch shares.
#[derive(WorthEntity)]
#[worth(name = "bank.regulator", scope = home)]
pub struct Regulator {
    pub code: i64,
}

/// A risk assessment staff write as formulas over a sensitive score, each
/// formula as sensitive as the score it may read.
#[derive(WorthEntity)]
#[worth(name = "bank.assessment")]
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
#[derive(worth_query_decl::WorthRelation)]
#[worth(
    name = "bank.guarantees",
    from = Customer,
    to = Account,
    max_out = 1,
    identifiable
)]
pub struct Guarantees {
    pub cap: i64,
}

#[derive(WorthIndex)]
#[worth(name = "bank.by_credit_limit", on = Account, ordered(credit_limit))]
pub struct ByCreditLimit;

#[derive(WorthIndex)]
#[worth(name = "bank.credit_alias", on = Account, ordered(credit_limit))]
pub struct CreditAlias;

#[derive(worth_query_decl::WorthGroup)]
#[worth(name="bank.by_memo.group",groups(Allocation by (Allocation::MEMO_CODE)))]
pub struct Memos;

#[derive(worth_query_decl::WorthReduction)]
#[worth(name="bank.by_memo", group=Memos,leaf(Allocation::USD_CENTS),summary=worth_query_decl::ExactSum<i64>)]
pub struct ByMemo;

/// No account's credit limit is negative; a refusal names the field.
pub struct CreditFloor;

impl ::worth_query_decl::__macro::WorthDeclaration for CreditFloor {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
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
#[worth(name = "bank.dashboard", from = Account, public, order_by(label),
        select(label, balance, available_credit), limit = 20)]
pub struct Dashboard;

/// Every account by label, and nothing else of it.
#[derive(WorthQuery)]
#[worth(name = "bank.accounts", from = Account, public, order_by(label), select(label))]
pub struct Accounts;

#[derive(Clone, Default)]
pub struct BankHooks {
    pub home: Arc<OnceLock<Home<Bank>>>,
    pub actor: Arc<OnceLock<EntityId>>,
    pub schedule_calls: Arc<AtomicUsize>,
    pub answers: Arc<Mutex<Vec<i128>>>,
    pub counts: Arc<Mutex<Vec<u64>>>,
    pub seen_pairs: Arc<Mutex<Vec<(u64, i128)>>>,
    pub tries: Arc<Mutex<usize>>,
}

#[derive(Clone, Debug, worth_query_decl::WorthBinaryValue)]
#[worth(name = "bank.op")]
#[repr(u8)]
pub enum BankOp {
    InScope {
        scope: ScopeKey,
    } = 1,
    InsertHub {
        code: BoundedString<8>,
    } = 2,
    SetHubCode {
        hub: EntityRef<ClearingHub>,
        code: BoundedString<8>,
    } = 3,
    InsertCustomer {
        name: BoundedString<32>,
    } = 4,
    InsertCustomerKeyed {
        key: BoundedString<64>,
        name: BoundedString<32>,
    } = 5,
    SetCustomerName {
        customer: EntityRef<Customer>,
        name: BoundedString<32>,
    } = 6,
    DeleteCustomer {
        customer: EntityRef<Customer>,
    } = 7,
    DeleteLastCustomer = 8,
    MoveCustomerScope {
        customer: EntityRef<Customer>,
        scope: ScopeKey,
    } = 9,
    InsertAccount {
        owner: EntityRef<Customer>,
        hub: EntityRef<ClearingHub>,
        label: BoundedString<32>,
    } = 10,
    InsertAccountOnLastCustomer {
        hub: EntityRef<ClearingHub>,
        label: BoundedString<32>,
        region: BoundedString<8>,
        balance: i64,
        credit_limit: i64,
        keyed: Option<BoundedString<64>>,
    } = 11,
    SetAccountLabel {
        account: EntityRef<Account>,
        label: BoundedString<32>,
    } = 12,
    SetAccountRegion {
        account: EntityRef<Account>,
        region: BoundedString<8>,
    } = 13,
    SetAccountNote {
        account: EntityRef<Account>,
        note: Option<BoundedString<64>>,
    } = 14,
    SetAccountTaxId {
        account: EntityRef<Account>,
        tax_id: BoundedString<16>,
    } = 15,
    SetAccountSsn {
        account: EntityRef<Account>,
        ssn: Option<BoundedString<16>>,
    } = 16,
    SetAccountCreditLimit {
        account: EntityRef<Account>,
        credit_limit: i64,
    } = 17,
    SetAccountRate {
        account: EntityRef<Account>,
        rate: Decimal,
    } = 18,
    SetAccountFee {
        account: EntityRef<Account>,
        source: BoundedString<64>,
    } = 19,
    SetAccountOwner {
        account: EntityRef<Account>,
        owner: EntityRef<Customer>,
    } = 20,
    SetAccountHub {
        account: EntityRef<Account>,
        hub: EntityRef<ClearingHub>,
    } = 21,
    SetAccountTags {
        account: EntityRef<Account>,
        tags: BTreeSet<BoundedString<16>>,
    } = 22,
    SetAccountSigners {
        account: EntityRef<Account>,
        signers: BTreeSet<EntityRef<Customer>>,
    } = 23,
    AddAccountBalance {
        account: EntityRef<Account>,
        delta: i64,
    } = 24,
    ExpectAccountTags {
        account: EntityRef<Account>,
        tags: Option<BTreeSet<BoundedString<16>>>,
    } = 25,
    ClearAccountCollateral {
        account: EntityRef<Account>,
    } = 26,
    AttachAccountCollateral {
        account: EntityRef<Account>,
        ticket: InlineBytes<64>,
    } = 27,
    SealAccountPin {
        account: EntityRef<Account>,
        pin: BoundedString<16>,
        master_key_byte: u8,
    } = 28,
    DeleteAccount {
        account: EntityRef<Account>,
    } = 29,
    MoveAccountScope {
        account: EntityRef<Account>,
        scope: ScopeKey,
    } = 30,
    InsertSubAccount {
        parent: EntityRef<Account>,
        principal: Decimal,
    } = 31,
    InsertSubAccountOnLastAccount {
        principal: Decimal,
    } = 32,
    InsertSubAccountKeyed {
        key: BoundedString<64>,
        parent: EntityRef<Account>,
        principal: Decimal,
    } = 33,
    InsertSubAccountChild {
        key: BoundedString<64>,
        parent: EntityRef<Account>,
        principal: Decimal,
    } = 34,
    SetSubAccountPrincipal {
        sub: EntityRef<SubAccount>,
        principal: Decimal,
    } = 35,
    SetSubAccountParent {
        sub: EntityRef<SubAccount>,
        parent: EntityRef<Account>,
    } = 36,
    DeleteSubAccount {
        sub: EntityRef<SubAccount>,
    } = 37,
    MoveSubAccountScope {
        sub: EntityRef<SubAccount>,
        scope: ScopeKey,
    } = 38,
    InsertAllocation {
        account: EntityRef<Account>,
        pocket: i64,
        usd_cents: i64,
    } = 39,
    InsertAllocationOnLastAccount {
        pocket: i64,
        usd_cents: i64,
    } = 40,
    SetAllocationCents {
        allocation: EntityRef<Allocation>,
        usd_cents: i64,
    } = 41,
    SetAllocationPocket {
        allocation: EntityRef<Allocation>,
        pocket: i64,
    } = 42,
    DeleteAllocation {
        allocation: EntityRef<Allocation>,
    } = 43,
    DeleteLastAllocation = 44,
    InsertRegulator {
        code: i64,
    } = 45,
    DeleteRegulator {
        regulator: EntityRef<Regulator>,
    } = 46,
    InsertAssessment {
        base: i64,
        score: i64,
        probe: BoundedString<64>,
        hidden: BoundedString<64>,
    } = 47,
    SetAssessmentProbe {
        assessment: EntityRef<Assessment>,
        source: BoundedString<64>,
    } = 48,
    SetAssessmentHidden {
        assessment: EntityRef<Assessment>,
        source: BoundedString<64>,
    } = 49,
    SetAssessmentRegulator {
        assessment: EntityRef<Assessment>,
        regulator: Option<EntityRef<Regulator>>,
    } = 50,
    RelateGuarantees {
        from: EntityRef<Customer>,
        to: EntityRef<Account>,
        cap: i64,
    } = 51,
    RelateGuaranteesOnLastCustomer {
        to: EntityRef<Account>,
        cap: i64,
    } = 52,
    RelateGuaranteesAnon {
        from: EntityRef<Customer>,
        to: EntityRef<Account>,
    } = 53,
    UnrelateGuaranteesAnon {
        from: EntityRef<Customer>,
        to: EntityRef<Account>,
    } = 54,
    SetGuaranteesCap {
        id: EntityId,
        cap: i64,
    } = 55,
    RewireGuarantees {
        id: EntityId,
        from: EntityRef<Customer>,
        to: EntityRef<Account>,
    } = 56,
    UnrelateGuarantees {
        id: EntityId,
    } = 57,
    ReadGuarantees {
        id: EntityId,
    } = 58,
    ScheduleDailyTeller = 59,
    ReadAccountLabel {
        account: EntityRef<Account>,
    } = 60,
    ReadAccountTaxId {
        account: EntityRef<Account>,
    } = 61,
    GetAccountRow {
        account: EntityRef<Account>,
    } = 62,
    ReadModifyWriteLabel {
        account: EntityRef<Account>,
        delta: i64,
    } = 63,
    AssertPocketTotal {
        owner: EntityRef<Account>,
        pocket: i64,
        expected_count: u64,
        expected_sum: i64,
    } = 64,
}

#[derive(Debug, Default, Clone, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.bank_out",version=1,life=owner)]
pub struct BankOut {
    pub hubs: worth_query_decl::BoundedVec<EntityRef<ClearingHub>, 4096>,
    pub customers: worth_query_decl::BoundedVec<EntityRef<Customer>, 4096>,
    pub accounts: worth_query_decl::BoundedVec<EntityRef<Account>, 4096>,
    pub subs: worth_query_decl::BoundedVec<EntityRef<SubAccount>, 4096>,
    pub allocations: worth_query_decl::BoundedVec<EntityRef<Allocation>, 4096>,
    pub regulators: worth_query_decl::BoundedVec<EntityRef<Regulator>, 4096>,
    pub assessments: worth_query_decl::BoundedVec<EntityRef<Assessment>, 4096>,
    pub guarantees: worth_query_decl::BoundedVec<GuaranteeKey, 4096>,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="bank.guarantee_key",version=1,life=owner)]
pub struct GuaranteeKey([u8; 16]);
impl GuaranteeKey {
    pub fn edge(self) -> RelationId<Guarantees> {
        RelationId::new(EntityId::from_le_bytes(self.0)).unwrap()
    }
}

#[worth_query_host::action(ephemeral, name = "bank.inspect_guarantee", writes(Guarantees))]
pub fn inspect_guarantee(
    w: &mut Draft<'_, Bank, InspectGuarantee>,
    id: [u8; 16],
) -> Result<Option<(EntityRef<Customer>, EntityRef<Account>, i64)>, Error> {
    let edge = RelationId::<Guarantees>::new(EntityId::from_le_bytes(id))?;
    Ok(w.edge(edge)?.map(|(from, to, p)| (from, to, p.cap)))
}

/// A teller opens, edits and closes anything at the bank.
#[derive(WorthAction)]
#[worth(
    name = "bank.teller",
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
pub struct Teller {
    pub ops: worth_query_decl::BoundedVec<BankOp, 4096>,
}

impl Teller {
    pub fn ops(ops: impl Into<Vec<BankOp>>) -> Self {
        Self {
            ops: worth_query_decl::BoundedVec::new(ops.into()).unwrap(),
        }
    }
}

impl<P> worth_query_host::InstalledAction<P> for Teller
where
    P: worth_query_decl::WorthProgram
        + Declares<worth_query_decl::lowering::Entity, Customer>
        + Declares<worth_query_decl::lowering::Entity, ClearingHub>
        + Declares<worth_query_decl::lowering::Entity, Account>
        + Declares<worth_query_decl::lowering::Entity, SubAccount>
        + Declares<worth_query_decl::lowering::Entity, Allocation>
        + Declares<worth_query_decl::lowering::Entity, Regulator>
        + Declares<worth_query_decl::lowering::Entity, Assessment>
        + Declares<worth_query_decl::lowering::Relation, Guarantees>
        + Declares<worth_query_decl::lowering::Reduction, ByPocket>
        + Declares<Action, DailyTeller>
        + Declares<Action, Self>,
{
    type Made = BankOut;
    type Refusal = Error;

    fn apply(
        w: &mut Draft<'_, P, Self>,
        input: Self,
        _resources: &P::Resources,
    ) -> Result<Self::Made, Self::Refusal> {
        let mut out = BankOut::default();
        for op in input.ops.as_slice().iter().cloned() {
            match op {
                BankOp::InScope { scope } => {
                    w.in_scope(scope);
                }
                BankOp::InsertHub { code } => {
                    out.hubs.try_push(w.insert(ClearingHub { code })?)?;
                }
                BankOp::SetHubCode { hub, code } => w.set(hub, ClearingHub::CODE, code)?,
                BankOp::InsertCustomer { name } => {
                    out.customers.try_push(w.insert(Customer { name })?)?;
                }
                BankOp::InsertCustomerKeyed { key, name } => {
                    out.customers
                        .try_push(w.insert_keyed(&TextKey(key), Customer { name })?)?;
                }
                BankOp::SetCustomerName { customer, name } => {
                    w.set(customer, Customer::NAME, name)?;
                }
                BankOp::DeleteCustomer { customer } => w.delete(customer)?,
                BankOp::DeleteLastCustomer => {
                    let customer = *out.customers.last().unwrap();
                    w.delete(customer)?;
                }
                BankOp::MoveCustomerScope { customer, scope } => w.move_scope(customer, scope)?,
                BankOp::InsertAccount { owner, hub, label } => {
                    let mut row = account(owner, hub, label.as_str());
                    row.label = label;
                    out.accounts.try_push(w.insert(row)?)?;
                }
                BankOp::InsertAccountOnLastCustomer {
                    hub,
                    label,
                    region,
                    balance,
                    credit_limit,
                    keyed,
                } => {
                    let owner = *out.customers.last().unwrap();
                    let mut row = account(owner, hub, label.as_str());
                    row.label = label;
                    row.region = region;
                    row.balance = Counter::new(balance);
                    row.credit_limit = credit_limit;
                    let id = match keyed {
                        Some(k) => w.insert_keyed(&TextKey(k), row)?,
                        None => w.insert(row)?,
                    };
                    out.accounts.try_push(id)?;
                }
                BankOp::SetAccountLabel { account, label } => {
                    w.set(account, Account::LABEL, label)?;
                }
                BankOp::SetAccountRegion { account, region } => {
                    w.set(account, Account::REGION, region)?;
                }
                BankOp::SetAccountNote { account, note } => {
                    w.set(account, Account::NOTE, note)?;
                }
                BankOp::SetAccountTaxId { account, tax_id } => {
                    w.set(account, Account::TAX_ID, tax_id)?;
                }
                BankOp::SetAccountSsn { account, ssn } => w.set(account, Account::SSN, ssn)?,
                BankOp::SetAccountCreditLimit {
                    account,
                    credit_limit,
                } => {
                    w.set(account, Account::CREDIT_LIMIT, credit_limit)?;
                }
                BankOp::SetAccountRate { account, rate } => {
                    w.set(account, Account::RATE, rate)?;
                }
                BankOp::SetAccountFee { account, source } => {
                    w.set(account, Account::FEE, FormulaField::new(source.as_str()))?;
                }
                BankOp::SetAccountOwner { account, owner } => {
                    w.set(account, Account::OWNER, owner)?;
                }
                BankOp::SetAccountHub { account, hub } => {
                    w.set(account, Account::CLEARING_HUB, hub)?;
                }
                BankOp::SetAccountTags { account, tags } => {
                    w.set(account, Account::TAGS, tags)?;
                }
                BankOp::SetAccountSigners { account, signers } => {
                    w.set(account, Account::SIGNERS, signers)?;
                }
                BankOp::AddAccountBalance { account, delta } => {
                    w.add(account, Account::BALANCE, delta)?;
                }
                BankOp::ExpectAccountTags { account, tags } => {
                    w.expect_field(account, Account::TAGS, tags)?;
                }
                BankOp::ClearAccountCollateral { account } => {
                    w.set(account, Account::COLLATERAL, None)?;
                }
                BankOp::AttachAccountCollateral { account, ticket } => {
                    let ticket: worth_query_host::StagedBlobId = worth_value::decode_admitted(
                        ticket.as_bytes(),
                        worth_value::DecodeBudget::STORED,
                    )
                    .expect("staged blob ticket");
                    w.attach_blob(account, Account::COLLATERAL, ticket)?;
                }
                BankOp::SealAccountPin {
                    account,
                    pin,
                    master_key_byte,
                } => {
                    let keys = LocalKmsProvider::from_master_key([master_key_byte; 32]);
                    let kms = KmsScope::new("bank.account").unwrap();
                    w.seal(account, Account::PIN, &pin, (&keys, &kms))?;
                }
                BankOp::DeleteAccount { account } => w.delete(account)?,
                BankOp::MoveAccountScope { account, scope } => w.move_scope(account, scope)?,
                BankOp::InsertSubAccount { parent, principal } => {
                    out.subs.try_push(w.insert(SubAccount {
                        parent,
                        principal,
                        interest: decimal("0"),
                    })?)?;
                }
                BankOp::InsertSubAccountOnLastAccount { principal } => {
                    let parent = *out.accounts.last().unwrap();
                    out.subs.try_push(w.insert(SubAccount {
                        parent,
                        principal,
                        interest: decimal("0"),
                    })?)?;
                }
                BankOp::InsertSubAccountKeyed {
                    key,
                    parent,
                    principal,
                } => {
                    out.subs.try_push(w.insert_keyed(
                        &TextKey(key),
                        SubAccount {
                            parent,
                            principal,
                            interest: decimal("0"),
                        },
                    )?)?;
                }
                BankOp::InsertSubAccountChild {
                    key,
                    parent,
                    principal,
                } => {
                    out.subs.try_push(w.insert_child(
                        parent,
                        &TextKey(key),
                        SubAccount {
                            parent,
                            principal,
                            interest: decimal("0"),
                        },
                    )?)?;
                }
                BankOp::SetSubAccountPrincipal { sub, principal } => {
                    w.set(sub, SubAccount::PRINCIPAL, principal)?;
                }
                BankOp::SetSubAccountParent { sub, parent } => {
                    w.set(sub, SubAccount::PARENT, parent)?;
                }
                BankOp::DeleteSubAccount { sub } => w.delete(sub)?,
                BankOp::MoveSubAccountScope { sub, scope } => w.move_scope(sub, scope)?,
                BankOp::InsertAllocation {
                    account,
                    pocket,
                    usd_cents,
                } => {
                    out.allocations.try_push(w.insert(Allocation {
                        account,
                        pocket,
                        usd_cents,
                        memo_code: 0,
                    })?)?;
                }
                BankOp::InsertAllocationOnLastAccount { pocket, usd_cents } => {
                    let account = *out.accounts.last().unwrap();
                    out.allocations.try_push(w.insert(Allocation {
                        account,
                        pocket,
                        usd_cents,
                        memo_code: 0,
                    })?)?;
                }
                BankOp::SetAllocationCents {
                    allocation,
                    usd_cents,
                } => {
                    w.set(allocation, Allocation::USD_CENTS, usd_cents)?;
                }
                BankOp::SetAllocationPocket { allocation, pocket } => {
                    w.set(allocation, Allocation::POCKET, pocket)?;
                }
                BankOp::DeleteAllocation { allocation } => w.delete(allocation)?,
                BankOp::DeleteLastAllocation => {
                    let allocation = *out.allocations.last().unwrap();
                    w.delete(allocation)?;
                }
                BankOp::InsertRegulator { code } => {
                    out.regulators.try_push(w.insert(Regulator { code })?)?;
                }
                BankOp::DeleteRegulator { regulator } => w.delete(regulator)?,
                BankOp::InsertAssessment {
                    base,
                    score,
                    probe,
                    hidden,
                } => {
                    out.assessments.try_push(w.insert(Assessment {
                        regulator: None,
                        base,
                        score,
                        probe: FormulaField::new(probe.as_str()),
                        hidden: FormulaField::new(hidden.as_str()),
                    })?)?;
                }
                BankOp::SetAssessmentProbe { assessment, source } => {
                    w.set(
                        assessment,
                        Assessment::PROBE,
                        FormulaField::new(source.as_str()),
                    )?;
                }
                BankOp::SetAssessmentHidden { assessment, source } => {
                    w.set(
                        assessment,
                        Assessment::HIDDEN,
                        FormulaField::new(source.as_str()),
                    )?;
                }
                BankOp::SetAssessmentRegulator {
                    assessment,
                    regulator,
                } => {
                    w.set(assessment, Assessment::REGULATOR, regulator)?;
                }
                BankOp::RelateGuarantees { from, to, cap } => {
                    out.guarantees.try_push(GuaranteeKey(
                        w.relate_identified(from, to, Guarantees { cap })?
                            .id()
                            .to_le_bytes(),
                    ))?;
                }
                BankOp::RelateGuaranteesOnLastCustomer { to, cap } => {
                    let from = *out.customers.last().unwrap();
                    out.guarantees.try_push(GuaranteeKey(
                        w.relate_identified(from, to, Guarantees { cap })?
                            .id()
                            .to_le_bytes(),
                    ))?;
                }
                BankOp::RelateGuaranteesAnon { from, to } => w.relate::<Guarantees>(from, to)?,
                BankOp::UnrelateGuaranteesAnon { from, to } => {
                    w.unrelate::<Guarantees>(from, to)?;
                }
                BankOp::SetGuaranteesCap { id, cap } => {
                    let edge = RelationId::<Guarantees>::new(id)?;
                    w.set_payload(edge, Guarantees::CAP, cap)?;
                }
                BankOp::RewireGuarantees { id, from, to } => {
                    let edge = RelationId::<Guarantees>::new(id)?;
                    w.rewire(edge, from, to)?;
                }
                BankOp::UnrelateGuarantees { id } => {
                    let edge = RelationId::<Guarantees>::new(id)?;
                    w.unrelate_identified(edge)?;
                }
                BankOp::ReadGuarantees { id } => {
                    let edge = RelationId::<Guarantees>::new(id)?;
                    let _ = w.edge(edge)?;
                }
                BankOp::ScheduleDailyTeller => {
                    w.schedule::<DailyTeller>(
                        b"daily",
                        Temporal::Interval {
                            period: TickSpan::new(1_000_000).unwrap(),
                            missed: MissedTicks::CatchUpAll,
                        },
                    )?;
                }
                BankOp::ReadAccountLabel { account } => {
                    let _ = w.read_field(account, Account::LABEL)?;
                }
                BankOp::ReadAccountTaxId { account } => {
                    let _ = w.read_field(account, Account::TAX_ID)?;
                }
                BankOp::GetAccountRow { account } => {
                    let _ = w.get_row(account)?;
                }
                BankOp::ReadModifyWriteLabel { account, delta } => {
                    w.add(account, Account::BALANCE, delta)?;
                    let balance = w.read_field(account, Account::BALANCE)?.unwrap();
                    let row = w.get_row(account)?.unwrap();
                    let label = format!("{} ({})", row.label.as_str(), balance.total());
                    w.set(account, Account::LABEL, text(&label))?;
                    assert_eq!(w.read_field(account, Account::LABEL)?, Some(text(&label)));
                }
                BankOp::AssertPocketTotal {
                    owner,
                    pocket,
                    expected_count,
                    expected_sum,
                } => {
                    let answer = w.staged_total::<ByPocket>(
                        &worth_query_decl::lowering::GroupRef::<Pockets>::new(owner, (pocket,)),
                    )?;
                    assert_eq!(
                        (answer.count(), answer.sum()),
                        (expected_count, i128::from(expected_sum))
                    );
                }
            }
        }
        Ok(out)
    }
}

#[worth_query_host::action(name = "bank.daily_teller", writes(Account), schedule, with = BankHooks)]
pub fn daily_teller(
    _w: &mut Draft<'_, Bank, DailyTeller>,
    hooks: &BankHooks,
    _fire: &worth_query_host::Occurrence,
) -> Result<(), Error> {
    hooks.schedule_calls.fetch_add(1, Ordering::SeqCst);
    Ok(())
}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "bank.alloc_spec")]
pub struct AllocSpec {
    pub account: EntityRef<Account>,
    pub pocket: i64,
    pub usd_cents: i64,
}

#[derive(WorthAction)]
#[worth(
    name = "bank.reserve",
    subject = owner,
    writes(Allocation),
    reads(Account),
    effect = external
)]
pub struct Reserve {
    pub owner: EntityRef<Account>,
    pub summary: Option<BoundedString<64>>,
    pub allocations: worth_query_decl::BoundedVec<AllocSpec, 4096>,
    pub notice_operation: Option<u64>,
    pub check_initial_sum: Option<i64>,
}

impl<P> worth_query_host::InstalledAction<P> for Reserve
where
    P: worth_query_decl::lowering::ProgramScope
        + Declares<worth_query_decl::lowering::Entity, Account>
        + Declares<worth_query_decl::lowering::Entity, Allocation>
        + Declares<worth_query_decl::lowering::Reduction, ByPocket>
        + Declares<worth_query_decl::lowering::Effect, BankNotice>,
{
    type Made = Option<EntityRef<Allocation>>;
    type Refusal = Error;

    fn apply(
        w: &mut Draft<'_, P, Self>,
        input: Self,
        _resources: &P::Resources,
    ) -> Result<Self::Made, Self::Refusal> {
        if let Some(summary) = input.summary.as_ref() {
            w.summary(summary.as_str());
        }
        if let Some(expected) = input.check_initial_sum {
            assert_eq!(
                w.staged_total::<ByPocket>(&worth_query_decl::lowering::GroupRef::<Pockets>::new(
                    input.owner,
                    (7,)
                ))?
                .sum(),
                i128::from(expected)
            );
        }
        let mut hold = None;
        for spec in input.allocations.as_slice().iter().cloned() {
            let row = w.insert(Allocation {
                account: spec.account,
                pocket: spec.pocket,
                usd_cents: spec.usd_cents,
                memo_code: 0,
            })?;
            hold.get_or_insert(row);
        }
        if let Some(operation) = input.notice_operation {
            w.send(&BankNotice { operation })?;
        }
        Ok(hold)
    }
}

const REVIEW: worth_query_decl::QuorumExpr = worth_query_decl::QuorumExpr::AtLeast {
    count: std::num::NonZeroU8::MIN,
    ability: Ability::Merge,
    distinct_from_authors: true,
};

#[derive(WorthEntity)]
#[worth(name = "bank.price")]
pub struct Price {
    cents: i64,
}

#[derive(worth_query_decl::WorthApprovalCase)]
#[worth(name = "bank.price_of", subject = Allocation, output = Price, reads(Allocation::USD_CENTS))]
pub struct PriceOf;

pub fn pricing<P>(builder: worth_query_open::HomeBuilder<P>) -> worth_query_open::HomeBuilder<P>
where
    P: worth_query_decl::WorthProgram
        + Declares<Action, Reprice>
        + Declares<worth_query_decl::lowering::Entity, Allocation>
        + Declares<worth_query_decl::lowering::Entity, Account>
        + Declares<worth_query_decl::lowering::Producer, Headroom>
        + Declares<worth_query_decl::lowering::Producer, HeadroomAnyField>
        + Declares<worth_query_decl::lowering::Producer, Overreach>,
{
    let builder = builder
        .bind_recipe::<Headroom>(headroom)
        .bind_recipe::<HeadroomAnyField>(headroom)
        .bind_recipe::<Overreach>(|reads, beyond| {
            match beyond {
                Beyond::Label(account) => drop(reads.field(*account, Account::LABEL)?),
                Beyond::Whole(account) => drop(reads.view(*account)?),
            }
            Ok(0)
        });
    builder.bind_case::<Reprice>(|reads, id, _| {
        let cents = reads
            .field(id, Allocation::USD_CENTS)?
            .present()
            .ok_or_else(|| worth_query_host::Error::not_found_entity(id.id()))?;
        Ok(reads.case(Price { cents }))
    })
}

#[derive(WorthAction, Clone, Copy)]
#[worth(
    name = "bank.reprice",
    subject = allocation,
    writes(Allocation::USD_CENTS),
    quorum = REVIEW,
    approves = PriceOf
)]
pub struct Reprice {
    pub allocation: EntityRef<Allocation>,
    pub cents: i64,
}

impl<P> worth_query_host::InstalledAction<P> for Reprice
where
    P: worth_query_decl::lowering::ProgramScope
        + Declares<worth_query_decl::lowering::Entity, Allocation>,
{
    type Made = ();
    type Refusal = Error;

    fn apply(
        w: &mut Draft<'_, P, Self>,
        input: Self,
        _resources: &P::Resources,
    ) -> Result<Self::Made, Self::Refusal> {
        w.set(input.allocation, Allocation::USD_CENTS, input.cents)
    }
}

#[derive(Clone, Debug, worth_query_decl::WorthBinaryValue)]
#[worth(name = "bank.relabel_op")]
#[repr(u8)]
pub enum RelabelOp {
    SetLabel {
        account: EntityRef<Account>,
        label: BoundedString<32>,
    } = 1,
    SetNote {
        account: EntityRef<Account>,
        note: Option<BoundedString<64>>,
    } = 2,
    OrderedSetBoth {
        account: EntityRef<Account>,
        label: BoundedString<32>,
        note: Option<BoundedString<64>>,
    } = 3,
    TrySetCreditLimit {
        account: EntityRef<Account>,
        credit_limit: i64,
        ordered: bool,
    } = 4,
    TryDeleteAccount {
        account: EntityRef<Account>,
    } = 5,
    TryAddBalance {
        account: EntityRef<Account>,
        delta: i64,
    } = 6,
    CheckHiddenPockets {
        accounts: Vec<EntityRef<Account>>,
    } = 7,
}

/// Renames an account and annotates it, and writes nothing else.
#[derive(WorthAction)]
#[worth(
    name = "bank.relabel",
    writes(Account::LABEL, Account::NOTE),
    reads(Allocation)
)]
pub struct Relabel {
    pub ops: worth_query_decl::BoundedVec<RelabelOp, 4096>,
}

impl Relabel {
    pub fn ops(ops: impl Into<Vec<RelabelOp>>) -> Self {
        Self {
            ops: worth_query_decl::BoundedVec::new(ops.into()).unwrap(),
        }
    }
}

impl<P> worth_query_host::InstalledAction<P> for Relabel
where
    P: worth_query_decl::lowering::ProgramScope
        + Declares<worth_query_decl::lowering::Entity, Account>
        + Declares<worth_query_decl::lowering::Entity, Allocation>
        + Declares<worth_query_decl::lowering::Reduction, ByPocket>,
{
    type Made = ();
    type Refusal = Error;

    fn apply(
        w: &mut Draft<'_, P, Self>,
        input: Self,
        _resources: &P::Resources,
    ) -> Result<Self::Made, Self::Refusal> {
        for op in input.ops.as_slice().iter().cloned() {
            match op {
                RelabelOp::SetLabel { account, label } => {
                    w.set(account, Account::LABEL, label)?;
                }
                RelabelOp::SetNote { account, note } => {
                    w.set(account, Account::NOTE, note)?;
                }
                RelabelOp::OrderedSetBoth {
                    account,
                    label,
                    note,
                } => {
                    w.edit_ordered(
                        &[()],
                        |_, _| Ok(()),
                        |s, ()| {
                            s.set(account, Account::LABEL, label.clone())?;
                            s.set(account, Account::NOTE, note.clone())
                        },
                    )?;
                }
                RelabelOp::TrySetCreditLimit {
                    account,
                    credit_limit,
                    ordered,
                } => {
                    w.set(account, Account::LABEL, text("discard"))?;
                    if ordered {
                        w.edit_ordered(
                            &[()],
                            |_, _| Ok(()),
                            |s, ()| s.set(account, Account::CREDIT_LIMIT, credit_limit),
                        )?;
                    } else {
                        w.set(account, Account::CREDIT_LIMIT, credit_limit)?;
                    }
                }
                RelabelOp::TryDeleteAccount { account } => w.delete(account)?,
                RelabelOp::TryAddBalance { account, delta } => {
                    w.add(account, Account::BALANCE, delta)?;
                }
                RelabelOp::CheckHiddenPockets { accounts } => {
                    for id in accounts {
                        assert!(matches!(
                            w.staged_total::<ByPocket>(
                                &worth_query_decl::lowering::GroupRef::<Pockets>::new(id, (7,))
                            ),
                            Err(ref __e) if __e.not_found() == Some(id.id())
                        ));
                    }
                }
            }
        }
        Ok(())
    }
}

/// A draw against a guarantee edits only the balance and the edge's cap.
#[derive(WorthAction)]
#[worth(name = "bank.draw", writes(Account::BALANCE, Guarantees::CAP))]
pub struct Draw {
    pub account: EntityRef<Account>,
    pub delta: i64,
    pub guarantee_id: Option<worth_query_decl::InlineBytes<16>>,
    pub guarantee_cap: i64,
    pub try_owner: Option<EntityRef<Customer>>,
}

impl<P> worth_query_host::InstalledAction<P> for Draw
where
    P: worth_query_decl::lowering::ProgramScope
        + Declares<worth_query_decl::lowering::Entity, Account>
        + Declares<worth_query_decl::lowering::Entity, Customer>
        + Declares<worth_query_decl::lowering::Relation, Guarantees>,
{
    type Made = ();
    type Refusal = Error;

    fn apply(
        w: &mut Draft<'_, P, Self>,
        input: Self,
        _resources: &P::Resources,
    ) -> Result<Self::Made, Self::Refusal> {
        if let Some(owner) = input.try_owner {
            return w.set(input.account, Account::OWNER, owner);
        }
        w.add(input.account, Account::BALANCE, input.delta)?;
        if let Some(bytes) = input.guarantee_id {
            let raw: [u8; 16] = bytes.as_bytes().try_into().expect("16-byte entity id");
            let edge = RelationId::<Guarantees>::new(EntityId::from_le_bytes(raw))?;
            w.set_payload(edge, Guarantees::CAP, input.guarantee_cap)?;
        }
        Ok(())
    }
}

/// An account's headroom, memoized over its balance and credit limit
/// alone: an edit of any other field never moves it.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "bank.headroom", question = EntityRef<Account>, output = i64, memo(Account::BALANCE, Account::CREDIT_LIMIT), reads(Account::{BALANCE, CREDIT_LIMIT}))]
pub struct Headroom;

/// The same headroom with no field footprint: any edit of an account it
/// reads moves it.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "bank.headroom_any", question = EntityRef<Account>, output = i64, reads(Account::{BALANCE, CREDIT_LIMIT, LABEL}))]
pub struct HeadroomAnyField;

/// An account's headroom as its reader is disclosed it, one field at a time.
fn headroom<P: Declares<worth_query_decl::lowering::Entity, Account>, W>(
    reads: &worth_query_host::Confined<'_, P, W>,
    account: &EntityRef<Account>,
) -> Result<i64, worth_query_host::Demanded<worth_query_decl::lowering::NoRefusal>> {
    let limit = reads.field(*account, Account::CREDIT_LIMIT)?.present();
    let balance = reads.field(*account, Account::BALANCE)?.present();
    Ok(limit.unwrap_or(0) - balance.map_or(0, |balance| balance.total()))
}

/// Which read beyond a headroom's fields is tried.
#[derive(Clone, WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(name = "bank.beyond")]
#[repr(u8)]
pub enum Beyond {
    Label(EntityRef<Account>) = 1,
    Whole(EntityRef<Account>) = 2,
}

/// Reads what the same footprint does not hold.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "bank.overreach", question = Beyond, output = i64, memo(Account::BALANCE, Account::CREDIT_LIMIT), reads(Account::{BALANCE, CREDIT_LIMIT}))]
pub struct Overreach;

#[derive(Clone, Debug, worth_query_decl::WorthBinaryValue, worth_query_decl::WorthEffect)]
#[worth(name = "bank.notice", destination = 7, operation = 60)]
pub struct BankNotice {
    pub operation: u64,
}

worth_program! {
    pub struct Bank;
    name: "bank",
    version: 1,
    resources: [BankHooks],
    declare: [
        CreditFloor,
        ByCreditLimit,
        CreditAlias,
        Customer,
        ClearingHub,
        Account,
        SubAccount,
        Allocation,
        Regulator,
        Assessment,
        Teller, InspectGuarantee,
        DailyTeller,
        Relabel,
        Draw,
        Reprice,
        Reserve,
        super::derived_fields::CheckDerivedDraftReads,
        super::formula_disclosure::FailedFormulaWrite,
        super::pocket_actions::PrefixPairsCheck,
        super::pocket_actions::TwoHoldsWithdrawal,
        super::pocket_actions::RebaseRivalHolds,
        super::pocket_actions::EmptyProbeCheck,
        super::pocket_actions::EqualPairSubstitution,
        super::pocket_actions::RevocationFenceCheck,
        ByPocket,
        ByMemo,
        Dashboard,
        Accounts,
        Headroom,
        HeadroomAnyField,
        Overreach,
        Guarantees,
        BankNotice,
    ],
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

mod sessions;
pub use sessions::{
    account, act, act_teller, decimal, diverge, home, home_with_hooks, member, merge, open_account,
    open_hub, Opened,
};

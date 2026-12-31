//! The bank program the world runs: customers and their accounts kept in
//! one partition per bank, a clearing hub every bank may name, and an
//! identifiable guarantee a customer gives on an account. Every account
//! field declares how it merges, so two tellers' concurrent edits land
//! field by field.

use std::collections::BTreeSet;
use worth_query_host::SnapshotRead;

use worth_query_decl::lowering::{Action, ChangedKey, Declares, WorthAction, WorthInvariant};
use worth_query_decl::FormulaField;
use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, Counter, Decimal, EntityId,
    EntityRef, RebacPolicy, Scope, ScopeKey, ScopeRows, SecretField, Violation, WorthAction,
    WorthBinaryValue, WorthEntity, WorthIndex, WorthProjection, WorthQuery,
};
use worth_query_host::{
    Acted, BranchId, ConflictReview, Draft, Error, GrantTarget, Home, Run, Session, MAIN,
};
use worth_query_open::{HomeConfig, RamDisk, RamMedia};

use super::super::fixture::{clock, grant, text, HOME};

#[derive(WorthEntity)]
#[worth(name = "bank.customer")]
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
#[worth(name = "bank.account", partition_isolated, unique(ssn))]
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
#[worth(name = "bank.sub_account", disclosed_with = Account)]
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
pub struct Teller {}

#[derive(WorthAction)]
#[worth(name = "bank.reserve", writes(Allocation), effect = external)]
pub struct Reserve {}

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
#[worth(name = "bank.reprice", writes(Allocation::USD_CENTS), quorum = REVIEW, approves = PriceOf)]
pub struct Reprice {
    pub cents: i64,
}

/// Renames an account and annotates it, and writes nothing else.
#[derive(WorthAction)]
#[worth(name = "bank.relabel", writes(Account::LABEL, Account::NOTE))]
pub struct Relabel {}

/// A draw against a guarantee edits only the balance and the edge's cap.
#[derive(WorthAction)]
#[worth(name = "bank.draw", writes(Account::BALANCE, Guarantees::CAP))]
pub struct Draw {}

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
        Teller,
        Relabel,
        Draw,
        Reprice,
        Reserve,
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
    account, act, decimal, diverge, home, member, merge, open_account, open_hub, Opened,
};

//! The declared program the governance simulators run: items with an open
//! amount and a sensitive cost, a plain link between items whose endpoints
//! must both be writable, a filing relation grants inherit through (so a
//! filing edge is authorization-bearing), accounts owning debits under a
//! cross-row ceiling, a public query and a memoized producer.

use worth_query_decl::lowering::{ChangedKey, WorthInvariant};
use worth_query_decl::{
    worth_program, BranchAuthorization, RebacPolicy, Scope, ScopeRows, Violation, WorthAction,
    WorthEntity, WorthNameRole, WorthNamingScheme, WorthQuery,
};

#[derive(WorthEntity)]
#[worth(name = "gov.item")]
pub struct Item {
    pub amount: i64,
    #[worth(sensitive)]
    pub cost: i64,
}

/// A separate two-hop chain so the causal lens always has live data.
#[derive(WorthEntity)]
#[worth(name = "gov.chain")]
pub struct Chain {
    pub input: i64,
    #[worth(derived = "input + 1")]
    pub middle: i64,
    #[worth(derived = "middle + 1")]
    pub output: i64,
}

#[derive(WorthQuery)]
#[worth(name = "gov.chains", from = Chain, public, order_by(input))]
pub struct Chains;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "gov.role")]
#[repr(u16)]
pub enum Role {
    Root = 1,
}

#[derive(WorthNamingScheme)]
#[worth(name = "gov.names", entity = Chain, role = Role)]
pub struct Names;

/// A folder: a grant on it covers every item filed in it.
#[derive(WorthEntity)]
#[worth(name = "gov.folder")]
pub struct Folder {
    pub label: i64,
}

/// An account whose debits share one ceiling.
#[derive(WorthEntity)]
#[worth(name = "gov.account")]
pub struct Account {
    pub label: i64,
}

#[derive(WorthEntity)]
#[worth(name = "gov.debit", owned_by = Account, key = slot)]
pub struct Debit {
    pub slot: u16,
    pub amount: i64,
}

/// A plain edge between items: it carries no right.
#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "gov.linked", from = Item, to = Item)]
pub struct Linked;

/// An item filed in a folder: the folder's grants cover the item.
#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "gov.filed_in", from = Item, to = Folder)]
pub struct FiledIn;

#[derive(WorthQuery)]
#[worth(name = "gov.items", from = Item, public, order_by(amount))]
pub struct Items;

/// The items three at a time.
#[derive(WorthQuery)]
#[worth(name = "gov.item_pages", from = Item, public, order_by(amount), limit = 3)]
pub struct ItemPages;

#[derive(
    Clone, Debug, PartialEq, worth_query_decl::WorthBinaryValue, worth_query_decl::WorthQuestion,
)]
#[worth(name = "gov.tally")]
#[repr(u8)]
pub enum Tally {
    Costs(Vec<worth_query_decl::EntityRef<Item>>) = 1,
    Amounts(Vec<worth_query_decl::EntityRef<Item>>) = 2,
}

/// What a reader memoizes over items.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "gov.seen", question = Tally, output = i64, reads(Item::{AMOUNT,COST}), memo = none)]
pub struct Seen;

/// The most one account may be debited in total.
pub const CEILING: i64 = 100;

/// An account's debits never sum past [`CEILING`].
pub struct DebitCeiling;

impl ::worth_query_decl::__macro::WorthDeclaration for DebitCeiling {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
impl WorthInvariant for DebitCeiling {
    const NAME: &'static str = "gov.debit_ceiling";
    type Entity = Debit;

    fn prepare_scope(changed: ChangedKey<'_, Debit>) -> Scope<Debit> {
        Scope::children_of(changed.parent())
    }

    fn check(_: &Scope<Debit>, rows: ScopeRows<'_, Debit>) -> Result<(), Violation> {
        let mut total = 0;
        for row in rows.iter() {
            total += row.get(Debit::AMOUNT)?;
        }
        match total <= CEILING {
            true => Ok(()),
            false => Err(Violation::new(format!("debits total {total}"))),
        }
    }
}

/// Edits any row of the court's program.
#[derive(WorthAction)]
#[worth(
    name = "gov.edit",
    writes(Chain, Item, Folder, Account, Debit, Linked, FiledIn)
)]
pub struct Edit {}

const REVIEW: worth_query_decl::QuorumExpr = worth_query_decl::QuorumExpr::AtLeast {
    count: std::num::NonZeroU8::MIN,
    ability: worth_query_decl::Ability::Approve,
    distinct_from_authors: false,
};

#[derive(WorthEntity)]
#[worth(name = "gov.revision")]
pub struct Revision {
    #[worth(sensitive)]
    pub value: i64,
}

#[derive(worth_query_decl::WorthApprovalCase)]
#[worth(name = "gov.revision_of", subject = Folder, output = Revision, reads(Folder::LABEL))]
pub struct RevisionOf;

#[derive(worth_query_decl::WorthApprovalCase)]
#[worth(name = "gov.item_revision_of", subject = Item, output = Revision, reads(Item::COST))]
pub struct ItemRevisionOf;

#[derive(WorthAction)]
#[worth(name = "gov.revise", writes(Folder), quorum = REVIEW, approves = RevisionOf)]
pub struct Revise {
    pub label: i64,
}

#[derive(WorthAction)]
#[worth(name = "gov.revise_item", writes(Item), quorum = REVIEW, approves = ItemRevisionOf)]
pub struct ReviseItem {
    pub label: i64,
}

worth_program! {
    pub struct Gov;
    name: "gov.court",
    version: 1,
    declare: [DebitCeiling, Item, Folder, Account, Debit, Chain, Edit, Revise, ReviseItem, Names, Items, ItemPages, Chains, Seen, Linked, FiledIn],
    authorization: BranchAuthorization::all_from(
        RebacPolicy::new().inherit_through::<FiledIn>()
    ),
}

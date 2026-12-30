//! The declared program the governance simulators run: items with an open
//! amount and a sensitive cost, a plain link between items whose endpoints
//! must both be writable, a filing relation grants inherit through (so a
//! filing edge is authorization-bearing), accounts owning debits under a
//! cross-row ceiling, a public query and a memoized producer.

use worth_query_decl::{
    worth_program, BranchAuthorization, ChangedKey, RebacPolicy, Scope, ScopeRows, Violation,
    WorthAction, WorthInvariant, WorthNameRole, WorthNamingScheme, WorthProducer, WorthQuery,
    WorthRelation, WorthSchema,
};

#[derive(WorthSchema)]
#[worth(entity = "gov.item")]
pub struct Item {
    pub amount: i64,
    #[worth(sensitive)]
    pub cost: i64,
}

/// A separate two-hop chain so the causal lens always has live data.
#[derive(WorthSchema)]
#[worth(entity = "gov.chain")]
pub struct Chain {
    pub input: i64,
    #[worth(derived = "input + 1")]
    pub middle: i64,
    #[worth(derived = "middle + 1")]
    pub output: i64,
}

#[derive(WorthQuery)]
#[worth(query = "gov.chains", from = Chain, public, order_by(input))]
pub struct Chains;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(namespace = "gov.role")]
#[repr(u16)]
pub enum Role {
    Root = 1,
}

#[derive(WorthNamingScheme)]
#[worth(scheme = "gov.names", entity = Chain, role = Role)]
pub struct Names;

/// A folder: a grant on it covers every item filed in it.
#[derive(WorthSchema)]
#[worth(entity = "gov.folder")]
pub struct Folder {
    pub label: i64,
}

/// An account whose debits share one ceiling.
#[derive(WorthSchema)]
#[worth(entity = "gov.account")]
pub struct Account {
    pub label: i64,
}

#[derive(WorthSchema)]
#[worth(entity = "gov.debit", owned_by = Account, key = slot)]
pub struct Debit {
    pub slot: u16,
    pub amount: i64,
}

/// A plain edge between items: it carries no right.
#[derive(WorthSchema)]
#[worth(relation = "gov.linked", from = Item, to = Item)]
pub struct Linked;

/// An item filed in a folder: the folder's grants cover the item.
#[derive(WorthSchema)]
#[worth(relation = "gov.filed_in", from = Item, to = Folder)]
pub struct FiledIn;

#[derive(WorthQuery)]
#[worth(query = "gov.items", from = Item, public, order_by(amount))]
pub struct Items;

/// The items three at a time.
#[derive(WorthQuery)]
#[worth(query = "gov.item_pages", from = Item, public, order_by(amount), limit = 3)]
pub struct ItemPages;

#[derive(Clone, Debug, PartialEq, worth_query_decl::WorthBinaryValue)]
#[worth(namespace = "gov.tally")]
#[repr(u8)]
pub enum Tally {
    Costs(Vec<worth_query_decl::EntityRef<Item>>) = 1,
    Amounts(Vec<worth_query_decl::EntityRef<Item>>) = 2,
}
impl worth_query_decl::WorthQuestion for Tally {}

/// What a reader memoizes over items.
#[derive(WorthProducer)]
#[worth(producer = "gov.seen", question = Tally, evaluation = fresh, output = i64, reads(Item::{AMOUNT,COST}))]
pub struct Seen;

/// The most one account may be debited in total.
pub const CEILING: i64 = 100;

/// An account's debits never sum past [`CEILING`].
pub struct DebitCeiling;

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
    action = "gov.edit",
    writes(Chain, Item, Folder, Account, Debit, Linked, FiledIn)
)]
pub struct Edit {}

const REVIEW: worth_query_decl::QuorumExpr = worth_query_decl::QuorumExpr::AtLeast {
    count: std::num::NonZeroU8::MIN,
    ability: worth_query_decl::Ability::Approve,
    distinct_from_authors: false,
};

#[derive(WorthSchema)]
#[worth(entity = "gov.revision")]
pub struct Revision {
    #[worth(sensitive)]
    pub value: i64,
}

#[derive(WorthProducer)]
#[worth(producer = "gov.revision_of", case = Revision, required, evaluation = fresh, reads(Folder::LABEL, Item::COST))]
pub struct RevisionOf;

#[derive(WorthAction)]
#[worth(action = "gov.revise", writes(Folder), quorum = REVIEW, approves = RevisionOf)]
pub struct Revise {
    pub label: i64,
}

worth_program! {
    pub struct Gov;
    name: "gov.court",
    version: 1,
    entities: [Item, Folder, Account, Debit, Chain],
    relations: [Linked, FiledIn],
    queries: [Items, ItemPages, Chains],
    naming: [Names],
    rules: [DebitCeiling],
    actions: [Edit, Revise],
    producers: [Seen],
    authorization: BranchAuthorization::all_from(
        RebacPolicy::new().inherit_through(FiledIn::RELATION.kind())
    ),
}

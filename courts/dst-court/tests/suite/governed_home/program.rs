//! The declared program the governance simulators run: items with an open
//! amount and a sensitive cost, a plain link between items whose endpoints
//! must both be writable, a filing relation grants inherit through (so a
//! filing edge is authorization-bearing), accounts owning debits under a
//! cross-row ceiling, a public query and a memoized producer.

use super::{SetClock, OPEN, READONLY, SEALED};
use std::sync::Arc;
use std::time::Duration;
use worth_query_decl::lowering::{ChangedKey, WorthInvariant};
use worth_query_decl::{
    advanced_naming::WorthNameRole, advanced_naming::WorthNamingScheme, worth_program, BoundedVec,
    BranchAuthorization, EntityRef, RebacPolicy, Scope, ScopeKey, ScopeRows, Violation,
    WorthEntity,
};
use worth_query_host::{Draft, EntityName, Error};
use worth_query_open::MergePosture;
use worth_query_ops::{NameInput, NamingBatch, OpsDraftAdvancedExt, OpsDraftExt};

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

#[worth_query_decl::listing(name = "gov.chains", from = Chain, public, order_by(input))]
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

#[worth_query_decl::listing(name = "gov.items", from = Item, public, order_by(amount))]
pub struct Items;

/// The items three at a time.
#[worth_query_decl::listing(name = "gov.item_pages", from = Item, public, order_by(amount), limit = 3)]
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
#[worth_query_decl::question(name = "gov.seen", question = Tally, output = i64,)]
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

fn scope_of(code: u8) -> ScopeKey {
    match code {
        0 => OPEN,
        1 => READONLY,
        _ => SEALED,
    }
}

#[worth_query_host::action(name = "gov.insert_item", writes(Item))]
pub fn insert_item(
    d: &mut Draft<'_, Gov, InsertItem>,
    scope: u8,
    amount: i64,
    cost: i64,
) -> Result<EntityRef<Item>, Error> {
    d.in_scope(scope_of(scope)).insert(Item { amount, cost })
}

#[worth_query_host::action(ephemeral, name = "gov.insert_cost_items", writes(Item))]
pub fn insert_cost_items(
    d: &mut Draft<'_, Gov, InsertCostItems>,
    costs: BoundedVec<i64, 16>,
) -> Result<Vec<EntityRef<Item>>, Error> {
    costs
        .as_slice()
        .iter()
        .enumerate()
        .map(|(at, cost)| {
            d.in_scope(OPEN).insert(Item {
                amount: at as i64,
                cost: *cost,
            })
        })
        .collect()
}

#[worth_query_host::action(name = "gov.set_item_amount", writes(Item::AMOUNT))]
pub fn set_item_amount(
    d: &mut Draft<'_, Gov, SetItemAmount>,
    item: EntityRef<Item>,
    amount: i64,
) -> Result<(), Error> {
    d.set(item, Item::AMOUNT, amount)
}

#[worth_query_host::action(name = "gov.set_item_cost", writes(Item::COST))]
pub fn set_item_cost(
    d: &mut Draft<'_, Gov, SetItemCost>,
    item: EntityRef<Item>,
    cost: i64,
) -> Result<(), Error> {
    d.set(item, Item::COST, cost)
}

#[worth_query_host::action(name = "gov.edit_item", writes(Item::AMOUNT, Item::COST))]
pub fn edit_item(
    d: &mut Draft<'_, Gov, EditItem>,
    item: EntityRef<Item>,
    amount: Option<i64>,
    cost: Option<i64>,
) -> Result<(), Error> {
    if let Some(cost) = cost {
        d.set(item, Item::COST, cost)?;
    }
    if let Some(amount) = amount {
        d.set(item, Item::AMOUNT, amount)?;
    }
    Ok(())
}

#[worth_query_host::action(name = "gov.delete_item", writes(Item))]
pub fn delete_item(d: &mut Draft<'_, Gov, DeleteItem>, item: EntityRef<Item>) -> Result<(), Error> {
    d.delete(item)
}

#[worth_query_host::action(name = "gov.insert_folder", writes(Folder))]
pub fn insert_folder(
    d: &mut Draft<'_, Gov, InsertFolder>,
    scope: u8,
    label: i64,
) -> Result<EntityRef<Folder>, Error> {
    d.in_scope(scope_of(scope)).insert(Folder { label })
}

#[worth_query_host::action(name = "gov.insert_account", writes(Account))]
pub fn insert_account(
    d: &mut Draft<'_, Gov, InsertAccount>,
    scope: u8,
    label: i64,
) -> Result<EntityRef<Account>, Error> {
    d.in_scope(scope_of(scope)).insert(Account { label })
}

#[worth_query_host::action(name = "gov.insert_debit", writes(Debit))]
pub fn insert_debit(
    d: &mut Draft<'_, Gov, InsertDebit>,
    scope: u8,
    account: EntityRef<Account>,
    slot: u16,
    amount: i64,
) -> Result<EntityRef<Debit>, Error> {
    d.in_scope(scope_of(scope))
        .insert_owned(account, Debit { slot, amount })
}

#[worth_query_host::action(name = "gov.exceed_debit_ceiling", writes(Debit))]
pub fn exceed_debit_ceiling(
    d: &mut Draft<'_, Gov, ExceedDebitCeiling>,
    account: EntityRef<Account>,
) -> Result<EntityRef<Debit>, Error> {
    d.in_scope(OPEN).insert_owned(
        account,
        Debit {
            slot: 0,
            amount: CEILING,
        },
    )?;
    d.in_scope(OPEN)
        .insert_owned(account, Debit { slot: 1, amount: 1 })
}

#[worth_query_host::action(ephemeral, name = "gov.seed_chain", writes(Chain))]
pub fn seed_chain(
    d: &mut Draft<'_, Gov, SeedChain>,
) -> Result<(EntityRef<Chain>, EntityName, EntityName), Error> {
    let chain = |input| Chain {
        input,
        middle: 0,
        output: 0,
    };
    let parent = d.in_scope(READONLY).insert(chain(1))?;
    let peer = d.in_scope(SEALED).insert(chain(0))?;
    let child = d.in_scope(READONLY).insert(chain(2))?;
    let (visible, _) = d.name_entity(parent, "gov.names", b"origin")?;
    let (hidden, _) = d.name_entity(peer, "gov.names", b"sealed")?;
    let mut names = NamingBatch::new();
    names.merge(
        &[NameInput::Existing(visible), NameInput::Existing(hidden)],
        MergePosture::MintNew,
        child.id(),
    );
    d.rename::<Chain>(&names)?;
    Ok((child, visible, hidden))
}

#[worth_query_host::action(name = "gov.merge_hidden_chain", writes(Chain))]
pub fn merge_hidden_chain(
    d: &mut Draft<'_, Gov, MergeHiddenChain>,
    child: EntityRef<Chain>,
    name_bytes: [u8; 32],
) -> Result<(), Error> {
    let name = d.verify_name(name_bytes)?;
    let hidden = d.in_scope(SEALED).insert(Chain {
        input: 3,
        middle: 0,
        output: 0,
    })?;
    let (peer, _) = d.name_entity(hidden, "gov.names", b"another")?;
    let mut names = NamingBatch::new();
    names.merge(
        &[NameInput::Existing(name), NameInput::Existing(peer)],
        MergePosture::KeepParent(NameInput::Existing(name)),
        child.id(),
    );
    d.rename::<Chain>(&names)?;
    Ok(())
}

#[worth_query_host::action(ephemeral, name = "gov.seed_linked_items", writes(Item, Linked))]
pub fn seed_linked_items(
    d: &mut Draft<'_, Gov, SeedLinkedItems>,
    hidden: i64,
) -> Result<Vec<EntityRef<Item>>, Error> {
    let item = |amount| Item { amount, cost: 0 };
    let source = d.in_scope(OPEN).insert(item(0))?;
    let mut visible = vec![source];
    for n in 1..=hidden + 2 {
        let target = d.in_scope(OPEN).insert(item(n))?;
        d.relate::<Linked>(source, target)?;
        if n <= 2 {
            visible.push(target);
        }
    }
    Ok(visible)
}

#[worth_query_host::action(ephemeral, name = "gov.seed_disclosure_twin", writes(Item))]
pub fn seed_disclosure_twin(
    d: &mut Draft<'_, Gov, SeedDisclosureTwin>,
    amount: i64,
    hidden: u32,
) -> Result<(EntityRef<Item>, Vec<EntityRef<Item>>), Error> {
    let item = d.in_scope(OPEN).insert(Item { amount, cost: 1 })?;
    let sealed = (0..hidden)
        .map(|n| {
            d.in_scope(SEALED).insert(Item {
                amount: i64::from(n),
                cost: 1,
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok((item, sealed))
}

#[worth_query_host::action(
    name = "gov.edit_disclosure_twin",
    subject = item,
    writes(Item, Folder, FiledIn)
)]
pub fn edit_disclosure_twin(
    d: &mut Draft<'_, Gov, EditDisclosureTwin>,
    item: EntityRef<Item>,
    amount: i64,
    hiding: bool,
    at: i64,
    sealed: BoundedVec<EntityRef<Item>, 4>,
    refiled: Option<EntityRef<Item>>,
    left: Option<EntityRef<Folder>>,
) -> Result<Option<(EntityRef<Item>, EntityRef<Folder>)>, Error> {
    d.set(item, Item::AMOUNT, amount)?;
    if !hiding {
        return Ok(None);
    }
    d.set(item, Item::COST, at + 2)?;
    for row in sealed.as_slice() {
        d.set(*row, Item::AMOUNT, at)?;
    }
    let Some(row) = refiled else {
        return Ok(None);
    };
    if let Some(folder) = left {
        d.unrelate::<FiledIn>(row, folder)?;
    }
    let folder = d.in_scope(SEALED).insert(Folder { label: at })?;
    d.relate::<FiledIn>(row, folder)?;
    Ok(Some((row, folder)))
}

#[worth_query_host::action(name = "gov.seed_hidden_conflict", writes(Item))]
pub fn seed_hidden_conflict(
    d: &mut Draft<'_, Gov, SeedHiddenConflict>,
    hiding: bool,
) -> Result<(EntityRef<Item>, Option<EntityRef<Item>>), Error> {
    let public = d.in_scope(OPEN).insert(Item { amount: 1, cost: 1 })?;
    let sealed = match hiding {
        true => Some(d.in_scope(SEALED).insert(Item { amount: 1, cost: 1 })?),
        false => None,
    };
    Ok((public, sealed))
}

#[worth_query_host::action(name = "gov.edit_hidden_conflict", writes(Item::AMOUNT))]
pub fn edit_hidden_conflict(
    d: &mut Draft<'_, Gov, EditHiddenConflict>,
    public: Option<EntityRef<Item>>,
    sealed: Option<EntityRef<Item>>,
    amount: i64,
) -> Result<(), Error> {
    if let Some(public) = public {
        d.set(public, Item::AMOUNT, amount)?;
    }
    if let Some(sealed) = sealed {
        d.set(sealed, Item::AMOUNT, amount)?;
    }
    Ok(())
}

#[worth_query_host::action(ephemeral, name = "gov.seed_landing", writes(Item, Account))]
pub fn seed_landing(
    d: &mut Draft<'_, Gov, SeedLanding>,
    hiding: bool,
) -> Result<
    (
        EntityRef<Item>,
        EntityRef<Item>,
        EntityRef<Account>,
        EntityRef<Item>,
        Option<EntityRef<Item>>,
    ),
    Error,
> {
    let edited = d.in_scope(OPEN).insert(Item { amount: 1, cost: 1 })?;
    let linked = d.in_scope(OPEN).insert(Item { amount: 1, cost: 1 })?;
    let account = d.in_scope(OPEN).insert(Account { label: 1 })?;
    let shown = d.in_scope(SEALED).insert(Item { amount: 1, cost: 1 })?;
    let sealed = match hiding {
        true => Some(d.in_scope(SEALED).insert(Item { amount: 1, cost: 1 })?),
        false => None,
    };
    Ok((edited, linked, account, shown, sealed))
}

#[worth_query_host::action(
    name = "gov.edit_landing",
    writes(Item, Linked, Debit, Folder, FiledIn)
)]
pub fn edit_landing(
    d: &mut Draft<'_, Gov, EditLanding>,
    edited: EntityRef<Item>,
    linked: EntityRef<Item>,
    account: EntityRef<Account>,
    shown: EntityRef<Item>,
    sealed: Option<EntityRef<Item>>,
) -> Result<EntityRef<Debit>, Error> {
    d.set(edited, Item::AMOUNT, 5)?;
    d.relate::<Linked>(edited, linked)?;
    let debit = d
        .in_scope(OPEN)
        .insert_owned(account, Debit { slot: 0, amount: 3 })?;
    if let Some(sealed) = sealed {
        d.set(sealed, Item::AMOUNT, 9)?;
        d.relate::<Linked>(shown, sealed)?;
        let folder = d.in_scope(SEALED).insert(Folder { label: 1 })?;
        d.relate::<FiledIn>(sealed, folder)?;
    }
    Ok(debit)
}

#[worth_query_host::action(name = "gov.seed_target_write_auth", writes(Folder, Item, FiledIn))]
pub fn seed_target_write_auth(
    d: &mut Draft<'_, Gov, SeedTargetWriteAuth>,
    reparent: bool,
) -> Result<(EntityRef<Folder>, EntityRef<Folder>, EntityRef<Item>), Error> {
    let public = d.in_scope(SEALED).insert(Folder { label: 1 })?;
    let sealed_folder = d.in_scope(SEALED).insert(Folder { label: 2 })?;
    let item = d.in_scope(SEALED).insert(Item { amount: 9, cost: 9 })?;
    if reparent {
        d.relate::<FiledIn>(item, sealed_folder)?;
    }
    Ok((public, sealed_folder, item))
}

#[worth_query_host::action(name = "gov.refile_item", writes(FiledIn))]
pub fn refile_item(
    d: &mut Draft<'_, Gov, RefileItem>,
    item: EntityRef<Item>,
    from: Option<EntityRef<Folder>>,
    to: EntityRef<Folder>,
) -> Result<(), Error> {
    if let Some(from) = from {
        d.unrelate::<FiledIn>(item, from)?;
    }
    d.relate::<FiledIn>(item, to)
}

#[worth_query_host::action(name = "gov.link_items", writes(Linked))]
pub fn link_items(
    d: &mut Draft<'_, Gov, LinkItems>,
    from: EntityRef<Item>,
    to: EntityRef<Item>,
    unlink: bool,
) -> Result<(), Error> {
    if unlink {
        d.unrelate::<Linked>(from, to)
    } else {
        d.relate::<Linked>(from, to)
    }
}

#[worth_query_host::action(name = "gov.seed_clock_world", writes(Item))]
pub fn seed_clock_world(
    d: &mut Draft<'_, Gov, SeedClockWorld>,
) -> Result<(EntityRef<Item>, EntityRef<Item>), Error> {
    let sealed = d.in_scope(SEALED).insert(Item { amount: 7, cost: 1 })?;
    let open = d.in_scope(OPEN).insert(Item { amount: 1, cost: 1 })?;
    Ok((sealed, open))
}

#[worth_query_host::action(
    name = "gov.delayed_set_amount",
    writes(Item::AMOUNT),
    with = Arc<SetClock>
)]
pub fn delayed_set_amount(
    d: &mut Draft<'_, Gov, DelayedSetAmount>,
    clock: &Arc<SetClock>,
    item: EntityRef<Item>,
    amount: i64,
    advance_micros: u64,
) -> Result<(), Error> {
    if advance_micros > 0 {
        clock.forward(Duration::from_micros(advance_micros));
    }
    d.set(item, Item::AMOUNT, amount)
}

const REVIEW: worth_query_decl::QuorumExpr = worth_query_decl::QuorumExpr::AtLeast {
    count: std::num::NonZeroU8::MIN,
    ability: worth_query_decl::Ability::Approve,
    distinct_from_authors: false,
};

#[derive(WorthEntity)]
#[worth(binary, name = "gov.revision")]
pub struct Revision {
    #[worth(sensitive)]
    pub value: i64,
}

#[worth_query_host::read(program=Gov,name="gov.revision_of")]
pub fn revision_of(
    reads: &worth_query_host::Reads,
    folder: worth_query_decl::EntityRef<Folder>,
) -> worth_query_host::Answer<Revision> {
    let value = reads
        .field(folder, Folder::LABEL)?
        .present()
        .ok_or_else(|| worth_query_host::Error::not_found_entity(folder.id()))?;
    Ok(Revision { value })
}

#[worth_query_host::read(program=Gov,name="gov.item_revision_of")]
pub fn item_revision_of(
    reads: &worth_query_host::Reads,
    item: worth_query_decl::EntityRef<Item>,
) -> worth_query_host::Answer<Revision> {
    let value = reads
        .field(item, Item::COST)?
        .present()
        .ok_or_else(|| worth_query_host::Error::not_found_entity(item.id()))?;
    Ok(Revision { value })
}

#[worth_query_host::action(
    name = "gov.revise",
    subject = folder,
    writes(Folder),
    quorum(REVIEW,reviewing=revision_of)
)]
pub fn revise(
    d: &mut Draft<'_, Gov, Revise>,
    folder: EntityRef<Folder>,
    label: i64,
) -> Result<(), Error> {
    d.set(folder, Folder::LABEL, label)
}

#[worth_query_host::action(
    name = "gov.revise_item",
    subject = item,
    writes(Item),
    quorum(REVIEW,reviewing=item_revision_of)
)]
pub fn revise_item(
    d: &mut Draft<'_, Gov, ReviseItem>,
    item: EntityRef<Item>,
    label: i64,
) -> Result<(), Error> {
    d.set(item, Item::AMOUNT, label)
}

worth_program! {
    pub struct Gov;
    name: "gov.court",
    version: 1,
    resources: [Arc<SetClock>],
    declare: [ItemRevisionOf,RevisionOf,
        DebitCeiling,
        Item,
        Folder,
        Account,
        Debit,
        Chain,
        InsertItem,
        InsertCostItems,
        SetItemAmount,
        SetItemCost,
        EditItem,
        DeleteItem,
        InsertFolder,
        InsertAccount,
        InsertDebit,
        ExceedDebitCeiling,
        SeedChain,
        MergeHiddenChain,
        SeedLinkedItems,
        SeedDisclosureTwin,
        EditDisclosureTwin,
        SeedHiddenConflict,
        EditHiddenConflict,
        SeedLanding,
        EditLanding,
        SeedTargetWriteAuth,
        RefileItem,
        LinkItems,
        SeedClockWorld,
        DelayedSetAmount,
        Revise,
        ReviseItem,
        Names,
        Items,
        ItemPages,
        Chains,
        Seen,
        Linked,
        FiledIn,
    ],
    authorization: BranchAuthorization::all_from(
        RebacPolicy::new().inherit_through::<FiledIn>()
    ),
}

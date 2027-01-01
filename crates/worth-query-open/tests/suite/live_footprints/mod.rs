//! A live page watches exactly the fields its query reads: a commit to
//! another table or to a field it neither selects, compares, filters nor
//! orders by wakes it never, and a change to a field its principal may not
//! read is as if it never happened. What it delivers is only what changed:
//! an update carries the fields whose disclosure moved, and applying the
//! frames rebuilds the page a fresh query reads. It moves the changed rows
//! alone until a batch is too dense, then rebuilds, folds a field its
//! query does not show without showing it, and a revocation reaches it at
//! once, whatever its pace holds back.

mod density;
mod folds;
mod patches;
mod placements;
mod predicates;
mod revocation;
mod sharing;
mod wakes;

use crate::suite::one_job::AskOnce;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use worth_query_decl::lowering::{FieldRef, PageSpec};
use worth_query_decl::{
    lowering::DisclosedField, lowering::WritableField, worth_program, BoundedString,
    BranchAuthorization, EntityId, EntityRef, RebacPolicy, ScopeKey, WorthBinaryValue, WorthEntity,
};
use worth_query_host::{Draft, Error, Home, LivePage, Session};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia};

use super::fixture::{clock, principal, text, Held, EDITOR, HOME, VIEWER};

#[derive(Debug, WorthEntity)]
#[worth(name = "ledger.entry")]
pub struct Entry {
    pub amount: i64,
    pub label: BoundedString<32>,
    #[worth(merge = "additive_set")]
    pub tags: std::collections::BTreeSet<i64>,
    #[worth(sensitive)]
    pub risk: i64,
}

#[worth_query_decl::listing(name = "ledger.entries", from = Entry, public, select(amount, label, tags, risk))]
pub struct Entries;

#[derive(Debug, WorthEntity)]
#[worth(name = "ledger.account")]
pub struct Account {
    pub label: BoundedString<32>,
    pub rank: i64,
    pub note: BoundedString<64>,
    #[worth(sensitive)]
    pub risk: i64,
    pub code: i64,
    pub open: i64,
}

#[derive(WorthEntity)]
#[worth(name = "ledger.customer")]
pub struct Customer {
    pub name: BoundedString<32>,
}

/// A wide row: a title and nine cells.
#[derive(Debug, WorthEntity)]
#[worth(name = "ledger.sheet")]
pub struct Sheet {
    pub title: BoundedString<16>,
    pub c0: i64,
    pub c1: i64,
    pub c2: i64,
    pub c3: i64,
    pub c4: i64,
    pub c5: i64,
    pub c6: i64,
    pub c7: i64,
    pub c8: i64,
}

impl Sheet {
    pub fn titled(title: &str) -> Self {
        Self {
            title: text(title),
            c0: 0,
            c1: 1,
            c2: 2,
            c3: 3,
            c4: 4,
            c5: 5,
            c6: 6,
            c7: 7,
            c8: 8,
        }
    }
}

/// The three lowest-ranked accounts: their label, rank and risk.
#[worth_query_decl::listing(name = "ledger.top_accounts", from = Account, public, order_by(rank),
        select(label, rank, risk), limit = 3)]
pub struct TopAccounts;

/// The open accounts of one code by label, showing their rank: it
/// compares `code`, filters on `open`, orders by `label` and selects `rank`.
#[worth_query_decl::listing(name = "ledger.open_by_code", from = Account, public, filter = "open > 0",
        order_by(label), select(rank))]
pub struct OpenByCode {
    pub code: i64,
}

/// Every sheet's title, by title: one field of ten.
#[worth_query_decl::listing(name = "ledger.titles", from = Sheet, public, order_by(title), select(title))]
pub struct Titles;

/// Every account's label, by label.
#[worth_query_decl::listing(name = "ledger.labels", from = Account, public, order_by(label), select(label))]
pub struct Labels;

#[derive(WorthEntity)]
#[worth(name = "ledger.member", principal)]
pub struct Member {
    pub code: i64,
    pub rank: i64,
}

#[worth_query_decl::listing(name = "ledger.members_by_code", from = Member, public, select(rank))]
pub struct MembersByCode {
    pub code: i64,
}

#[derive(worth_query_decl::WorthIndex)]
#[worth(name = "ledger.member_code", on = Member, ordered(code))]
pub struct MemberCode;
#[worth_query_decl::listing(name = "ledger.codes", from = Account, public, order_by(code), select(code))]
pub struct Codes;

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "ledger.op")]
#[repr(u8)]
pub enum LedgerOp {
    InsertAccount {
        scope: Option<u64>,
        label: BoundedString<32>,
        rank: i64,
        code: i64,
    } = 1,
    FillAccounts {
        count: i64,
    } = 2,
    SetAccountLabel {
        row: EntityRef<Account>,
        value: BoundedString<32>,
    } = 3,
    SetAccountRank {
        row: EntityRef<Account>,
        value: i64,
    } = 4,
    SetAccountNote {
        row: EntityRef<Account>,
        value: BoundedString<64>,
    } = 5,
    SetAccountRisk {
        row: EntityRef<Account>,
        value: i64,
    } = 6,
    SetAccountCode {
        row: EntityRef<Account>,
        value: i64,
    } = 7,
    SetAccountOpen {
        row: EntityRef<Account>,
        value: i64,
    } = 8,
    DeleteAccount {
        row: EntityRef<Account>,
    } = 9,
    InsertCustomer {
        name: BoundedString<32>,
    } = 10,
    InsertSheets {
        prefix: BoundedString<16>,
        count: i64,
    } = 11,
    InsertEntry {
        amount: i64,
        label: BoundedString<32>,
        tags: std::collections::BTreeSet<i64>,
        risk: i64,
    } = 12,
    SetEntryAmount {
        row: EntityRef<Entry>,
        value: i64,
    } = 13,
    SetEntryLabel {
        row: EntityRef<Entry>,
        value: BoundedString<32>,
    } = 14,
    SetEntryTags {
        row: EntityRef<Entry>,
        value: std::collections::BTreeSet<i64>,
    } = 15,
    SetEntryRisk {
        row: EntityRef<Entry>,
        value: i64,
    } = 16,
    PlaceMember {
        scope: Option<u64>,
        who: EntityId,
        code: i64,
        rank: i64,
    } = 17,
    DeleteMember {
        row: EntityRef<Member>,
    } = 18,
    MoveMemberScope {
        row: EntityRef<Member>,
        scope: u64,
    } = 19,
    SetMemberRank {
        row: EntityRef<Member>,
        value: i64,
    } = 20,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.ledger_result",version=1,life=owner)]
pub struct LedgerResult {
    pub accounts: worth_query_decl::BoundedVec<EntityRef<Account>, 4096>,
    pub entries: worth_query_decl::BoundedVec<EntityRef<Entry>, 4096>,
    pub members: worth_query_decl::BoundedVec<EntityRef<Member>, 4096>,
}

#[worth_query_host::action(name = "ledger.edit", writes(Account, Customer, Sheet, Member, Entry))]
pub fn edit(
    d: &mut Draft<'_, Ledger, Edit>,
    ops: worth_query_decl::BoundedVec<LedgerOp, 4096>,
) -> Result<LedgerResult, Error> {
    use worth_query_ops::OpsDraftAdvancedExt;
    let mut out = LedgerResult::default();
    for op in ops.as_slice().iter().cloned() {
        match op {
            LedgerOp::InsertAccount {
                scope,
                label,
                rank,
                code,
            } => {
                let row = Account {
                    label,
                    rank,
                    note: text("quiet"),
                    risk: 5,
                    code,
                    open: 1,
                };
                let id = match scope {
                    Some(raw) => d.in_scope(ScopeKey::__from_raw_storage(raw)).insert(row)?,
                    None => d.insert(row)?,
                };
                out.accounts.try_push(id)?;
            }
            LedgerOp::FillAccounts { count } => {
                for rank in 0..count {
                    out.accounts
                        .try_push(d.insert(account(&format!("a{rank}"), rank))?)?;
                }
            }
            LedgerOp::SetAccountLabel { row, value } => d.set(row, Account::LABEL, value)?,
            LedgerOp::SetAccountRank { row, value } => d.set(row, Account::RANK, value)?,
            LedgerOp::SetAccountNote { row, value } => d.set(row, Account::NOTE, value)?,
            LedgerOp::SetAccountRisk { row, value } => d.set(row, Account::RISK, value)?,
            LedgerOp::SetAccountCode { row, value } => d.set(row, Account::CODE, value)?,
            LedgerOp::SetAccountOpen { row, value } => d.set(row, Account::OPEN, value)?,
            LedgerOp::DeleteAccount { row } => d.delete(row)?,
            LedgerOp::InsertCustomer { name } => {
                d.insert(Customer { name })?;
            }
            LedgerOp::InsertSheets { prefix, count } => {
                for at in 0..count {
                    d.insert(Sheet::titled(&format!("{prefix}{at:02}")))?;
                }
            }
            LedgerOp::InsertEntry {
                amount,
                label,
                tags,
                risk,
            } => {
                out.entries.try_push(d.insert(Entry {
                    amount,
                    label,
                    tags,
                    risk,
                })?)?;
            }
            LedgerOp::SetEntryAmount { row, value } => d.set(row, Entry::AMOUNT, value)?,
            LedgerOp::SetEntryLabel { row, value } => d.set(row, Entry::LABEL, value)?,
            LedgerOp::SetEntryTags { row, value } => d.set(row, Entry::TAGS, value)?,
            LedgerOp::SetEntryRisk { row, value } => d.set(row, Entry::RISK, value)?,
            LedgerOp::PlaceMember {
                scope,
                who,
                code,
                rank,
            } => {
                let row = Member { code, rank };
                let id = match scope {
                    Some(raw) => d
                        .in_scope(ScopeKey::__from_raw_storage(raw))
                        .place_principal(who, row)?,
                    None => d.place_principal(who, row)?,
                };
                out.members.try_push(id)?;
            }
            LedgerOp::DeleteMember { row } => d.delete(row)?,
            LedgerOp::MoveMemberScope { row, scope } => {
                d.move_scope(row, ScopeKey::__from_raw_storage(scope))?;
            }
            LedgerOp::SetMemberRank { row, value } => d.set(row, Member::RANK, value)?,
        }
    }
    Ok(out)
}

#[derive(worth_query_decl::WorthIndex)]
#[worth(name = "ledger.by_code", on = Account, ordered(code))]
pub struct ByCode;

#[derive(worth_query_decl::WorthIndex)]
#[worth(name = "ledger.by_risk", on = Account, ordered(risk))]
pub struct ByRisk;

#[worth_query_decl::listing(name = "ledger.by_rank", from = Account, public, select(code))]
pub struct ByRank {
    pub rank: i64,
}

#[worth_query_decl::listing(name = "ledger.at_risk", from = Account, public, select(rank))]
pub struct AtRisk {
    pub risk: i64,
}

worth_program! {
    pub struct Ledger;
    name: "ledger.core",
    version: 1,



    declare: [ByCode, ByRisk, MemberCode, Account, Customer, Sheet, Member, Entry, Edit, TopAccounts, OpenByCode, Labels, Titles, ByRank, AtRisk, MembersByCode, Codes, Entries],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// A ledger home on a manual clock, with an editor and a viewer who may
/// not read sensitive fields.
pub struct World {
    pub clock: Arc<ManualClock>,
    pub home: Home<Ledger>,
    pub editor: Session<Ledger>,
    pub viewer: Session<Ledger>,
}

pub fn world() -> World {
    configured(std::convert::identity)
}

pub fn configured(configure: impl FnOnce(HomeConfig) -> HomeConfig) -> World {
    let clock = clock();
    let config = configure(
        HomeConfig::new(HOME, clock.clone(), CursorKey::new([7; 32]))
            .birth_key(crate::suite::fixture::paired_key()),
    );
    let home = worth_query_open::HomeBuilder::<Ledger>::new(RamMedia::new(&RamDisk::new()), config)
        .open()
        .unwrap()
        .0;
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    World {
        clock,
        home,
        editor,
        viewer,
    }
}

pub fn account(label: &str, rank: i64) -> Account {
    Account {
        label: text(label),
        rank,
        note: text("quiet"),
        risk: 5,
        code: 1,
        open: 1,
    }
}

/// Runs `ops` as one commit of `session`.
pub fn apply(session: &Session<Ledger>, ops: Vec<LedgerOp>) -> LedgerResult {
    session
        .act(Edit {
            ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
        })
        .unwrap()
}

pub fn insert(session: &Session<Ledger>, label: &str, rank: i64) -> EntityRef<Account> {
    apply(
        session,
        vec![LedgerOp::InsertAccount {
            scope: None,
            label: text(label),
            rank,
            code: 1,
        }],
    )
    .accounts[0]
}

#[derive(Clone, Copy, Debug)]
pub enum Intervening {
    None,
    WithheldField,
    HiddenRow,
}

/// Keep both deliveries alive across the caller's pointer comparisons.
pub fn with_entry_patches(
    edit: Intervening,
    check: impl FnOnce([worth_query_host::FieldPatch<Entry>; 2]),
) {
    use worth_query_decl::{Ability, Rights};
    use worth_query_host::{Frame, Grant, GrantTarget, Pace, RowDelta};

    let World {
        home,
        editor,
        viewer,
        ..
    } = world();
    let entry_op = || LedgerOp::InsertEntry {
        amount: 1,
        label: text("old"),
        tags: [1].into(),
        risk: 5,
    };
    let entries = apply(&editor, vec![entry_op(), entry_op()]).entries;
    let (row, other) = (entries[0], entries[1]);
    home.govern(|tx| {
        tx.grant(&Grant::deny(
            worth_query_host::grant_named(b"private"),
            viewer.principal(),
            Rights::of(&[Ability::Read]),
            GrantTarget::Entity(other.id()),
        ))
    })
    .unwrap();
    let mut twins = [0, 1].map(|index| {
        let mut live = viewer.live(Entries, Pace::immediate()).unwrap();
        let Frame::Reset(page) = live.poll().unwrap() else {
            panic!("expected initial page")
        };
        assert_eq!(page.rows().len(), 1);
        (index, live)
    });
    apply(
        &editor,
        vec![
            LedgerOp::SetEntryAmount { row, value: 42 },
            LedgerOp::SetEntryLabel {
                row,
                value: text("updated"),
            },
            LedgerOp::SetEntryTags {
                row,
                value: [1, 2].into(),
            },
        ],
    );
    let patches = twins.each_mut().map(|(index, live)| {
        if *index == 1 {
            match edit {
                Intervening::None => {}
                Intervening::WithheldField => {
                    apply(&editor, vec![LedgerOp::SetEntryRisk { row, value: 9 }]);
                }
                Intervening::HiddenRow => {
                    apply(
                        &editor,
                        vec![LedgerOp::SetEntryLabel {
                            row: other,
                            value: text("private"),
                        }],
                    );
                }
            }
        }
        let Frame::Delta(changes) = live.poll().unwrap() else {
            panic!("expected delta")
        };
        let [RowDelta::Update { entity, fields }]: [_; 1] = changes.try_into().unwrap() else {
            panic!("expected one update")
        };
        assert_eq!(entity, row.id());
        assert_eq!(fields.len(), 3);
        fields
    });
    check(patches);
}

/// Inserts `count` accounts ranked `0..count` in one commit.
pub fn fill(session: &Session<Ledger>, count: i64) -> Vec<EntityRef<Account>> {
    apply(session, vec![LedgerOp::FillAccounts { count }])
        .accounts
        .to_vec()
}

pub trait AccountFieldOp<F>: Sized {
    fn into_ledger_op(self, row: EntityRef<Account>) -> LedgerOp;
}

impl
    AccountFieldOp<
        <Account as worth_query_decl::lowering::GroupField<{ Account::LABEL.position() }>>::Marker,
    > for BoundedString<32>
{
    fn into_ledger_op(self, row: EntityRef<Account>) -> LedgerOp {
        LedgerOp::SetAccountLabel { row, value: self }
    }
}
impl
    AccountFieldOp<
        <Account as worth_query_decl::lowering::GroupField<{ Account::RANK.position() }>>::Marker,
    > for i64
{
    fn into_ledger_op(self, row: EntityRef<Account>) -> LedgerOp {
        LedgerOp::SetAccountRank { row, value: self }
    }
}
impl
    AccountFieldOp<
        <Account as worth_query_decl::lowering::GroupField<{ Account::NOTE.position() }>>::Marker,
    > for BoundedString<64>
{
    fn into_ledger_op(self, row: EntityRef<Account>) -> LedgerOp {
        LedgerOp::SetAccountNote { row, value: self }
    }
}
impl
    AccountFieldOp<
        <Account as worth_query_decl::lowering::GroupField<{ Account::RISK.position() }>>::Marker,
    > for i64
{
    fn into_ledger_op(self, row: EntityRef<Account>) -> LedgerOp {
        LedgerOp::SetAccountRisk { row, value: self }
    }
}
impl
    AccountFieldOp<
        <Account as worth_query_decl::lowering::GroupField<{ Account::CODE.position() }>>::Marker,
    > for i64
{
    fn into_ledger_op(self, row: EntityRef<Account>) -> LedgerOp {
        LedgerOp::SetAccountCode { row, value: self }
    }
}
impl
    AccountFieldOp<
        <Account as worth_query_decl::lowering::GroupField<{ Account::OPEN.position() }>>::Marker,
    > for i64
{
    fn into_ledger_op(self, row: EntityRef<Account>) -> LedgerOp {
        LedgerOp::SetAccountOpen { row, value: self }
    }
}

pub fn set<T, F>(
    session: &Session<Ledger>,
    row: EntityRef<Account>,
    _field: FieldRef<Account, T, F>,
    value: T,
) where
    Account: WritableField<F, Edit>,
    T: worth_query_decl::lowering::FieldType + AccountFieldOp<F>,
{
    apply(session, vec![value.into_ledger_op(row)]);
}

/// `live` held, with the wakes its `on_dirty` delivered.
pub fn held<Q: PageSpec>(live: LivePage<Ledger, Q>) -> (Held<Ledger, Q>, Arc<AtomicU64>) {
    let wakes = Arc::new(AtomicU64::new(0));
    let woken = wakes.clone();
    live.on_dirty(move || {
        woken.fetch_add(1, Ordering::SeqCst);
    })
    .unwrap();
    (Held::new(live), wakes)
}

/// What a page shows of each row: its entity and its label, rank and risk
/// as disclosed.
pub type Shown = Vec<(EntityId, [Option<DisclosedField>; 3])>;

pub fn shown(rows: &[worth_query_host::DisclosedEntity<Account>]) -> Shown {
    (rows.iter())
        .map(|row| {
            (
                row.entity(),
                [
                    row.field(Account::LABEL).cloned(),
                    row.field(Account::RANK).cloned(),
                    row.field(Account::RISK).cloned(),
                ],
            )
        })
        .collect()
}

/// Asserts the page `page` built from its frames is the one a fresh query
/// of `session` reads now, field by field.
pub fn matches_fresh(page: &Held<Ledger, TopAccounts>, session: &Session<Ledger>) {
    let fresh = session.pin().unwrap().query(TopAccounts).unwrap();
    assert_eq!(
        shown(page.rows()),
        shown(fresh.rows()),
        "the frames rebuild the page a fresh query reads"
    );
}

mod display;

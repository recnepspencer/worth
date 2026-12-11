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

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, EntityRef, FieldRef, RebacPolicy,
    WorthAction, WorthQuery, WorthSchema, WritableField,
};
use worth_query_host::{
    Acted, CursorKey, DisclosedField, Draft, EntityId, Home, HomeConfig, Live, ManualClock,
    RamDisk, RamMedia, Run, Session,
};

use super::fixture::{clock, principal, text, Held, EDITOR, HOME, VIEWER};

#[derive(Debug, WorthSchema)]
#[worth(entity = "ledger.account")]
pub struct Account {
    pub label: BoundedString<32>,
    pub rank: i64,
    pub note: BoundedString<64>,
    #[worth(sensitive)]
    pub risk: i64,
    pub code: i64,
    pub open: i64,
}

#[derive(WorthSchema)]
#[worth(entity = "ledger.customer")]
pub struct Customer {
    pub name: BoundedString<32>,
}

/// A wide row: a title and nine cells.
#[derive(Debug, WorthSchema)]
#[worth(entity = "ledger.sheet")]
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
#[derive(WorthQuery)]
#[worth(query = "ledger.top_accounts", from = Account, public, order_by(rank),
        select(label, rank, risk), limit = 3)]
pub struct TopAccounts;

/// The open accounts of one code by label, showing their rank: it
/// compares `code`, filters on `open`, orders by `label` and selects `rank`.
#[derive(WorthQuery)]
#[worth(query = "ledger.open_by_code", from = Account, public, filter = "open > 0",
        order_by(label), select(rank))]
pub struct OpenByCode {
    pub code: i64,
}

/// Every sheet's title, by title: one field of ten.
#[derive(WorthQuery)]
#[worth(query = "ledger.titles", from = Sheet, public, order_by(title), select(title))]
pub struct Titles;

/// Every account's label, by label.
#[derive(WorthQuery)]
#[worth(query = "ledger.labels", from = Account, public, order_by(label), select(label))]
pub struct Labels;

#[derive(WorthSchema)]
#[worth(entity = "ledger.member", principal)]
pub struct Member {
    pub code: i64,
    pub rank: i64,
}

#[derive(WorthQuery)]
#[worth(query = "ledger.members_by_code", from = Member, public, select(rank))]
pub struct MembersByCode {
    pub code: i64,
}

#[derive(worth_query_decl::WorthManagedIndex)]
#[worth(index = "ledger.member_code", on = Member, ordered(code))]
pub struct MemberCode;
#[derive(WorthQuery)]
#[worth(query = "ledger.codes", from = Account, public, order_by(code), select(code))]
pub struct Codes;

#[derive(WorthAction)]
#[worth(action = "ledger.edit", writes(Account, Customer, Sheet, Member))]
pub struct Edit {}

#[derive(worth_query_decl::WorthManagedIndex)]
#[worth(index = "ledger.by_code", on = Account, ordered(code))]
pub struct ByCode;

#[derive(worth_query_decl::WorthManagedIndex)]
#[worth(index = "ledger.by_risk", on = Account, ordered(risk))]
pub struct ByRisk;

#[derive(WorthQuery)]
#[worth(query = "ledger.by_rank", from = Account, public, select(code))]
pub struct ByRank {
    pub rank: i64,
}

#[derive(WorthQuery)]
#[worth(query = "ledger.at_risk", from = Account, public, select(rank))]
pub struct AtRisk {
    pub risk: i64,
}

worth_program! {
    pub struct Ledger;
    name: "ledger.core",
    version: 1,
    entities: [Account, Customer, Sheet, Member],
    queries: [TopAccounts, OpenByCode, Labels, Titles, ByRank, AtRisk, MembersByCode, Codes],
    indexes: [ByCode, ByRisk, MemberCode],
    actions: [Edit],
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
    let clock = clock();
    let config = HomeConfig::new(HOME, clock.clone(), CursorKey::new([7; 32]));
    let home = Home::<Ledger>::open(RamMedia::new(&RamDisk::new()), config)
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

/// Runs `edit` as one commit of `session`.
pub fn commit<R>(
    session: &Session<Ledger>,
    edit: impl FnMut(&mut Draft<'_, Ledger, Edit>) -> Result<R, worth_query_host::Error>,
) -> R {
    session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, edit)
        .and_then(Acted::executed)
        .unwrap()
        .0
}

pub fn insert(session: &Session<Ledger>, label: &str, rank: i64) -> EntityRef<Account> {
    commit(session, |w| w.insert(account(label, rank)))
}

/// Inserts `count` accounts ranked `0..count` in one commit.
pub fn fill(session: &Session<Ledger>, count: i64) -> Vec<EntityRef<Account>> {
    commit(session, |w| {
        (0..count)
            .map(|rank| w.insert(account(&format!("a{rank}"), rank)))
            .collect()
    })
}

pub fn set<T, const F: u16>(
    session: &Session<Ledger>,
    row: EntityRef<Account>,
    field: FieldRef<Account, T, F>,
    value: T,
) where
    Account: WritableField<F>,
    T: worth_query_host::FieldType,
{
    let mut value = Some(value);
    commit(session, |w| w.set(row, field, value.take().unwrap()));
}

/// `live` held, with the wakes its `on_dirty` delivered.
pub fn held<Q: WorthQuery>(live: Live<Ledger, Q>) -> (Held<Ledger, Q>, Arc<AtomicU64>) {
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

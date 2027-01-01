//! A grouped live view keeps each bucket's fold current as rows move: a
//! changed row touches at most its old bucket and its new one, a frame
//! tells only the buckets whose fold changed, a bucket left with no row is
//! removed, and the buckets always equal a fresh grouping of the rows the
//! principal may read. It wakes only for the fields its query reads and the
//! ones it groups and folds by, a withheld key or value is as if absent,
//! and a revocation reaches it at once.

mod buckets;
mod footprint_vectors;
mod oracle;
mod s8;
mod scale;
mod wakes;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use worth_query_decl::lowering::{Disclosed, FieldType, WorthQuery};
use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, Counter, EntityRef, RebacPolicy,
    ScopeKey, WorthBinaryValue, WorthEntity, WorthQuery,
};
use worth_query_host::{Aggregate, Draft, Error, Frame, GroupDelta, Home, Session, SnapshotRead};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia};

use super::fixture::{clock, grant, principal, text, EDITOR, HOME, VIEWER};

#[derive(Debug, WorthEntity)]
#[worth(name = "desk.account")]
pub struct Account {
    pub label: BoundedString<16>,
    pub region: BoundedString<8>,
    pub balance: i64,
    pub credits: Counter,
    pub note: BoundedString<32>,
    pub open: i64,
    #[worth(sensitive)]
    pub desk: Option<BoundedString<8>>,
    #[worth(sensitive)]
    pub exposure: i64,
}

#[derive(WorthEntity)]
#[worth(name = "desk.customer")]
pub struct Customer {
    pub name: BoundedString<16>,
}

/// A narrow row kept by the hundred thousand.
#[derive(Debug, WorthEntity)]
#[worth(name = "desk.order")]
pub struct Order {
    pub color: BoundedString<8>,
    pub amount: i64,
}

/// Every account's label: it reads no region, balance or credit.
#[derive(WorthQuery)]
#[worth(name = "desk.labels", from = Account, public, order_by(label), select(label))]
pub struct Labels;

/// The open accounts' labels.
#[derive(WorthQuery)]
#[worth(name = "desk.open_labels", from = Account, public, filter = "open > 0",
        order_by(label), select(label))]
pub struct OpenLabels;

/// Every field of every open account: what a fresh grouping reads.
#[derive(WorthQuery)]
#[worth(name = "desk.open_accounts", from = Account, public, filter = "open > 0",
        order_by(label), limit = 500)]
pub struct OpenAccounts;

/// The first three of them.
#[derive(WorthQuery)]
#[worth(name = "desk.first_accounts", from = Account, public, filter = "open > 0",
        order_by(label), limit = 3)]
pub struct FirstAccounts;

#[derive(WorthQuery)]
#[worth(name = "desk.orders", from = Order, public, order_by(color), select(color))]
pub struct Orders;

#[derive(WorthEntity)]
#[worth(name = "desk.line")]
pub struct Line {
    pub quantity: i64,
    #[worth(derived = "quantity + 1")]
    pub band: i8,
}

#[derive(WorthQuery)]
#[worth(name = "desk.lines", from = Line, public, order_by(quantity), select(quantity))]
pub struct Lines;

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "desk.op")]
#[repr(u8)]
pub enum DeskOp {
    InsertAccount {
        scope: Option<ScopeKey>,
        label: BoundedString<16>,
        region: Key,
        balance: i64,
        note: BoundedString<32>,
        open: i64,
        desk: Option<Key>,
        exposure: i64,
    } = 1,
    SetAccountLabel {
        row: EntityRef<Account>,
        value: BoundedString<16>,
    } = 2,
    SetAccountRegion {
        row: EntityRef<Account>,
        value: Key,
    } = 3,
    SetAccountBalance {
        row: EntityRef<Account>,
        value: i64,
    } = 4,
    AddAccountCredits {
        row: EntityRef<Account>,
        delta: i64,
    } = 5,
    SetAccountNote {
        row: EntityRef<Account>,
        value: BoundedString<32>,
    } = 6,
    SetAccountOpen {
        row: EntityRef<Account>,
        value: i64,
    } = 7,
    SetAccountDesk {
        row: EntityRef<Account>,
        value: Option<Key>,
    } = 8,
    SetAccountExposure {
        row: EntityRef<Account>,
        value: i64,
    } = 9,
    MoveAccountScope {
        row: EntityRef<Account>,
        scope: ScopeKey,
    } = 10,
    DeleteAccount {
        row: EntityRef<Account>,
    } = 11,
    InsertCustomer {
        name: BoundedString<16>,
    } = 12,
    InsertLine {
        quantity: i64,
    } = 13,
    SetLineQuantity {
        row: EntityRef<Line>,
        quantity: i64,
    } = 14,
    InsertOrderBatch {
        start: u32,
        end: u32,
    } = 15,
    SetOrderColor {
        row: EntityRef<Order>,
        color: Key,
    } = 16,
}

#[derive(Debug, Default, Clone, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.desk_out",version=1,life=owner)]
pub struct DeskOut {
    pub accounts: worth_query_decl::BoundedVec<EntityRef<Account>, 4096>,
    pub lines: worth_query_decl::BoundedVec<EntityRef<Line>, 4096>,
    pub orders: worth_query_decl::BoundedVec<EntityRef<Order>, 4096>,
}

#[worth_query_host::action(name = "desk.edit", writes(Account, Customer, Order, Line))]
pub fn edit_desk(
    w: &mut Draft<'_, Desk, EditDesk>,
    ops: worth_query_decl::BoundedVec<DeskOp, 4096>,
) -> Result<DeskOut, Error> {
    let mut out = DeskOut::default();
    for op in ops.as_slice().iter().cloned() {
        match op {
            DeskOp::InsertAccount {
                scope,
                label,
                region,
                balance,
                note,
                open,
                desk,
                exposure,
            } => {
                let row = Account {
                    label,
                    region,
                    balance,
                    credits: Counter::new(0),
                    note,
                    open,
                    desk,
                    exposure,
                };
                let id = match scope {
                    Some(s) => w.in_scope(s).insert(row)?,
                    None => w.insert(row)?,
                };
                out.accounts.try_push(id)?;
            }
            DeskOp::SetAccountLabel { row, value } => w.set(row, Account::LABEL, value)?,
            DeskOp::SetAccountRegion { row, value } => w.set(row, Account::REGION, value)?,
            DeskOp::SetAccountBalance { row, value } => w.set(row, Account::BALANCE, value)?,
            DeskOp::AddAccountCredits { row, delta } => w.add(row, Account::CREDITS, delta)?,
            DeskOp::SetAccountNote { row, value } => w.set(row, Account::NOTE, value)?,
            DeskOp::SetAccountOpen { row, value } => w.set(row, Account::OPEN, value)?,
            DeskOp::SetAccountDesk { row, value } => w.set(row, Account::DESK, value)?,
            DeskOp::SetAccountExposure { row, value } => w.set(row, Account::EXPOSURE, value)?,
            DeskOp::MoveAccountScope { row, scope } => w.move_scope(row, scope)?,
            DeskOp::DeleteAccount { row } => w.delete(row)?,
            DeskOp::InsertCustomer { name } => {
                w.insert(Customer { name })?;
            }
            DeskOp::InsertLine { quantity } => {
                out.lines.try_push(w.insert(Line { quantity, band: 0 })?)?;
            }
            DeskOp::SetLineQuantity { row, quantity } => w.set(row, Line::QUANTITY, quantity)?,
            DeskOp::InsertOrderBatch { start, end } => {
                let mut first = None;
                for at in start..end {
                    let color = if at % 2 == 0 { "red" } else { "blue" };
                    let row = w.insert(Order {
                        color: key(color),
                        amount: 1,
                    })?;
                    first = first.or(Some(row));
                }
                if let Some(first) = first {
                    out.orders.try_push(first)?;
                }
            }
            DeskOp::SetOrderColor { row, color } => w.set(row, Order::COLOR, color)?,
        }
    }
    Ok(out)
}

#[worth_query_host::action(ephemeral, name = "desk.oracle_round", writes(Account))]
pub fn apply_oracle_round(
    w: &mut Draft<'_, Desk, ApplyOracleRound>,
    mut seed: u64,
    edits: u32,
    rows: worth_query_decl::BoundedVec<EntityRef<Account>, 4096>,
    mut born: u32,
) -> Result<(u64, Vec<EntityRef<Account>>, u32), Error> {
    const REGIONS: [&str; 4] = ["us", "eu", "apac", "latam"];
    let mut below = |bound: usize| -> usize {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % bound as u64) as usize
    };
    let mut rows = rows.as_slice().to_vec();
    for _ in 0..edits {
        let at = below(rows.len());
        match below(5) {
            0 => w.set(rows[at], Account::REGION, key(REGIONS[below(4)]))?,
            1 => w.set(rows[at], Account::BALANCE, below(21) as i64 - 10)?,
            2 => w.set(rows[at], Account::OPEN, below(2) as i64)?,
            3 if rows.len() > 8 => {
                let gone = rows.swap_remove(at);
                w.delete(gone)?;
            }
            _ => {
                born += 1;
                let region = REGIONS[below(4)];
                let row = w.insert(account(&format!("n{born}"), region, born as i64))?;
                rows.push(row);
            }
        }
    }
    Ok((seed, rows, born))
}

worth_program! {
    pub struct Desk;
    name: "desk.core",
    version: 1,



    declare: [
        Account, Customer, Order, Line, EditDesk, ApplyOracleRound,
        Labels, OpenLabels, OpenAccounts, FirstAccounts, Orders, Lines
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// A second partition: the viewer reads its rows, and the auditor reads
/// them without their sensitive fields.
pub const BRANCH_OFFICE: ScopeKey = ScopeKey::__from_raw_storage(5);

/// A desk home on a manual clock: an editor writing both partitions, a
/// viewer reading both without sensitive fields, and an auditor reading
/// sensitive fields on the shared partition alone.
pub struct World {
    pub clock: Arc<ManualClock>,
    pub home: Home<Desk>,
    pub editor: Session<Desk>,
    pub viewer: Session<Desk>,
    pub auditor: Session<Desk>,
}

pub fn world() -> World {
    let clock = clock();
    let config = HomeConfig::new(HOME, clock.clone(), CursorKey::new([7; 32]));
    let home = worth_query_open::HomeBuilder::<Desk>::new(RamMedia::new(&RamDisk::new()), config)
        .open()
        .unwrap()
        .0;
    let office = worth_query_host::GrantTarget::Scope(BRANCH_OFFICE);
    let editor = principal(&home, "editor", EDITOR);
    grant(&home, ("editor@office", editor), EDITOR, office);
    let viewer = principal(&home, "viewer", VIEWER);
    grant(&home, ("viewer@office", viewer), VIEWER, office);
    let auditor = principal(&home, "auditor", &[Ability::Read, Ability::ReadSensitive]);
    grant(&home, ("auditor@office", auditor), VIEWER, office);
    World {
        clock,
        editor: home.session(editor).unwrap(),
        viewer: home.session(viewer).unwrap(),
        auditor: home.session(auditor).unwrap(),
        home,
    }
}

pub type Key = BoundedString<8>;

pub fn key(name: &str) -> Key {
    text(name)
}

pub fn account(label: &str, region: &str, balance: i64) -> Account {
    Account {
        label: text(label),
        region: key(region),
        balance,
        credits: Counter::new(0),
        note: text("quiet"),
        open: 1,
        desk: None,
        exposure: 0,
    }
}

pub fn account_op(scope: Option<ScopeKey>, label: &str, region: &str, balance: i64) -> DeskOp {
    DeskOp::InsertAccount {
        scope,
        label: text(label),
        region: key(region),
        balance,
        note: text("quiet"),
        open: 1,
        desk: None,
        exposure: 0,
    }
}

/// Runs `ops` as one commit of `session`.
pub fn run(session: &Session<Desk>, ops: Vec<DeskOp>) -> DeskOut {
    session
        .act(EditDesk {
            ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
        })
        .unwrap()
}

pub fn insert(
    session: &Session<Desk>,
    label: &str,
    region: &str,
    balance: i64,
) -> EntityRef<Account> {
    run(session, vec![account_op(None, label, region, balance)]).accounts[0]
}

/// Unrelated commits: `count` customers, and a note on every one of `rows`
/// each time.
pub fn noise(session: &Session<Desk>, count: usize, rows: &[EntityRef<Account>]) {
    for at in 0..count {
        let mut ops = vec![DeskOp::InsertCustomer {
            name: text(&format!("c{at}")),
        }];
        for row in rows {
            ops.push(DeskOp::SetAccountNote {
                row: *row,
                value: text(&format!("n{at}")),
            });
        }
        run(session, ops);
    }
}

/// The fold of `values`.
pub fn fold(values: &[i64]) -> Aggregate {
    Aggregate {
        count: values.len() as u64,
        sum: values.iter().sum(),
        min: values.iter().min().copied(),
        max: values.iter().max().copied(),
    }
}

/// A grouped view a consumer holds: the buckets its frames built, and the
/// wakes its `on_dirty` delivered.
pub struct Board<Q: WorthQuery, K> {
    pub live: worth_query_host::LiveGroup<Desk, Q, K>,
    pub groups: BTreeMap<K, Aggregate>,
    pub wakes: Arc<AtomicU64>,
}

impl<Q: WorthQuery, K: FieldType + Ord + Clone + std::fmt::Debug> Board<Q, K> {
    pub fn new(live: worth_query_host::LiveGroup<Desk, Q, K>) -> Self {
        let wakes = Arc::new(AtomicU64::new(0));
        let woken = wakes.clone();
        (live.live().on_dirty(move || {
            woken.fetch_add(1, Ordering::SeqCst);
        }))
        .unwrap();
        Self {
            live,
            groups: BTreeMap::new(),
            wakes,
        }
    }

    /// Polls, applies the frame to the buckets held, and returns it.
    pub fn poll(&mut self) -> Frame<BTreeMap<K, Aggregate>, Vec<GroupDelta<K>>> {
        let frame = self.live.poll().unwrap();
        match &frame {
            Frame::Reset(groups) => self.groups = groups.clone(),
            Frame::Delta(changes) => {
                assert!(!changes.is_empty(), "a delta changes a bucket");
                for change in changes {
                    match change {
                        GroupDelta::Upsert { key, aggregate } => {
                            self.groups.insert(key.clone(), *aggregate);
                        }
                        GroupDelta::Remove { key } => {
                            assert!(self.groups.remove(key).is_some(), "removes a held bucket");
                        }
                    }
                }
            }
            Frame::Pending { .. } | Frame::Quiet => {}
        }
        frame
    }

    pub fn wakes(&self) -> u64 {
        self.wakes.load(Ordering::SeqCst)
    }
}

/// The open accounts' balances by region, grouped afresh from every row
/// `session` reads now.
pub fn regions(session: &Session<Desk>) -> BTreeMap<Key, Aggregate> {
    let page = session.pin().unwrap().query(OpenAccounts).unwrap();
    let mut values: BTreeMap<Key, Vec<i64>> = BTreeMap::new();
    for row in page.rows() {
        let (Disclosed::Present(region), Disclosed::Present(balance)) = (
            row.value(Account::REGION).unwrap(),
            row.value(Account::BALANCE).unwrap(),
        ) else {
            continue;
        };
        values.entry(region).or_default().push(balance);
    }
    (values.into_iter())
        .map(|(region, values)| (region, fold(&values)))
        .collect()
}

/// The open accounts' board by region, as `session` reads it.
pub fn region_board(session: &Session<Desk>) -> Board<OpenLabels, Key> {
    let live = session
        .live(OpenLabels, worth_query_host::Pace::immediate())
        .unwrap();
    Board::new(live.grouped(Account::REGION, Account::BALANCE))
}

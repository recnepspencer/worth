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

use worth_query_decl::lowering::{Disclosed, FieldRef, FieldType, WorthQuery};
use worth_query_decl::{
    lowering::WritableField, worth_program, Ability, BoundedString, BranchAuthorization, Counter,
    EntityRef, RebacPolicy, ScopeKey, WorthAction, WorthEntity, WorthQuery,
};
use worth_query_host::{
    Acted, Aggregate, Draft, Frame, GroupDelta, Home, Run, Session, SnapshotRead,
};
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

#[derive(WorthAction)]
#[worth(name = "desk.edit", writes(Account, Customer, Order, Line))]
pub struct Edit {}

worth_program! {
    pub struct Desk;
    name: "desk.core",
    version: 1,



    declare: [Account, Customer, Order, Line, Edit, Labels, OpenLabels, OpenAccounts, FirstAccounts, Orders, Lines],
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

/// Runs `edit` as one commit of `session`.
pub fn commit<R>(
    session: &Session<Desk>,
    mut edit: impl FnMut(&mut Draft<'_, Desk, Edit>) -> Result<R, worth_query_host::Error>,
) -> R {
    session
        .act(Run::fresh(session.principal(), Edit {}), |draft, _| {
            edit(draft)
        })
        .and_then(Acted::executed)
        .unwrap()
        .0
}

pub fn insert(
    session: &Session<Desk>,
    label: &str,
    region: &str,
    balance: i64,
) -> EntityRef<Account> {
    commit(session, |w| w.insert(account(label, region, balance)))
}

pub fn set<T: FieldType, const F: u16>(
    session: &Session<Desk>,
    row: EntityRef<Account>,
    field: FieldRef<Account, T, F>,
    value: T,
) where
    Account: WritableField<F>,
{
    let mut value = Some(value);
    commit(session, |w| w.set(row, field, value.take().unwrap()));
}

/// Unrelated commits: `count` customers, and a note on every one of `rows`
/// each time.
pub fn noise(session: &Session<Desk>, count: usize, rows: &[EntityRef<Account>]) {
    for at in 0..count {
        commit(session, |w| {
            w.insert(Customer {
                name: text(&format!("c{at}")),
            })?;
            for row in rows {
                w.set(*row, Account::NOTE, text(&format!("n{at}")))?;
            }
            Ok(())
        });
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

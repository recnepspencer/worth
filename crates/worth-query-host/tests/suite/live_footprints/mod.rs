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

/// A caller's decoder can remember which value it borrowed without
/// dereferencing that address after the call.
#[derive(Debug)]
pub struct Amount(pub i64, pub *const worth_query_host::Value);

impl worth_query_decl::__DerivedFieldMarker for Amount {}
impl worth_query_decl::FieldType for Amount {
    const SHAPE: worth_query_decl::FieldShape = i64::SHAPE;
    const IDENTITY: worth_query_decl::TypeFingerprint =
        worth_query_decl::TypeFingerprint::__derived_new("ledger.amount", 1);

    fn to_value(self) -> Result<worth_query_host::Value, worth_query_decl::Error> {
        self.0.to_value()
    }

    fn from_value(value: &worth_query_host::Value) -> Result<Self, worth_query_decl::Error> {
        Ok(Self(i64::from_value(value)?, std::ptr::from_ref(value)))
    }
}

#[derive(Debug, WorthSchema)]
#[worth(entity = "ledger.entry")]
pub struct Entry {
    #[worth(no_refs)]
    pub amount: Amount,
    pub label: BoundedString<32>,
    #[worth(merge = "additive_set")]
    pub tags: std::collections::BTreeSet<i64>,
    #[worth(sensitive)]
    pub risk: i64,
}

#[derive(WorthQuery)]
#[worth(query = "ledger.entries", from = Entry, public, select(amount, label, tags, risk))]
pub struct Entries;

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
#[worth(
    action = "ledger.edit",
    writes(Account, Customer, Sheet, Member, Entry)
)]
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
    entities: [Account, Customer, Sheet, Member, Entry],
    queries: [TopAccounts, OpenByCode, Labels, Titles, ByRank, AtRisk, MembersByCode, Codes, Entries],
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
    configured(std::convert::identity)
}

pub fn configured(configure: impl FnOnce(HomeConfig) -> HomeConfig) -> World {
    let clock = clock();
    let config = configure(HomeConfig::new(
        HOME,
        clock.clone(),
        CursorKey::new([7; 32]),
    ));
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
    use worth_query_host::{Ability, Frame, Grant, GrantTarget, Pace, Rights, RowDelta};

    let World {
        home,
        editor,
        viewer,
        ..
    } = world();
    let entry = || Entry {
        amount: Amount(1, std::ptr::null()),
        label: text("old"),
        tags: [1].into(),
        risk: 5,
    };
    let (row, other) = commit(&editor, |w| Ok((w.insert(entry())?, w.insert(entry())?)));
    let gov = home.governance();
    gov.grant(&Grant::deny(
        gov.grant_id(b"private"),
        viewer.principal(),
        Rights::of(&[Ability::Read]),
        GrantTarget::Entity(other.id()),
    ))
    .unwrap();
    let mut twins = [0, 1].map(|index| {
        let mut live = viewer.live(Entries, Pace::immediate()).unwrap();
        let Frame::Reset(page) = live.poll().unwrap() else {
            panic!("expected initial page")
        };
        assert_eq!(page.rows().len(), 1);
        (index, live)
    });
    commit(&editor, |w| {
        w.set(row, Entry::AMOUNT, Amount(42, std::ptr::null()))?;
        w.set(row, Entry::LABEL, text("updated"))?;
        w.set(row, Entry::TAGS, [1, 2].into())
    });
    let patches = twins.each_mut().map(|(index, live)| {
        if *index == 1 {
            match edit {
                Intervening::None => {}
                Intervening::WithheldField => commit(&editor, |w| w.set(row, Entry::RISK, 9)),
                Intervening::HiddenRow => {
                    commit(&editor, |w| w.set(other, Entry::LABEL, text("private")))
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

#[test]
fn display_validates_twenty_unchanged_producers_without_evaluating_them() {
    use super::fixture::{editor_home, Cad, Edit as PartEdit, Part, PartCount};
    use super::live_frames::{install, offered};
    use worth_query_host::{DisplayFrame, Reading, Shown};
    for edits in [1, 100] {
        let (home, s) = editor_home();
        let a = super::live_queries::insert(&s, "a", 3);
        let b = super::live_queries::insert(&s, "b", 0);
        let mut d = s.live_display().unwrap();
        install(&mut d);
        let demand = |v: &Shown<Cad>| {
            for i in 0..20u8 {
                assert_eq!(
                    v.pin()
                        .produce::<PartCount>(Reading::for_rows(&[i], &[a.id()]), |r| Ok(r
                            .view(a)?
                            .x
                            as u64
                            + u64::from(i)))
                        .unwrap(),
                    3 + u64::from(i)
                );
            }
        };
        demand(d.shown().unwrap());
        assert!(matches!(d.poll().unwrap(), DisplayFrame::Quiet));
        for i in 1..=edits {
            s.act::<PartEdit, _>(worth_query_host::Run::Fresh, s.principal(), None, |w| {
                w.set(b, Part::X, i)
            })
            .and_then(worth_query_host::Acted::executed)
            .unwrap();
        }
        let next = offered(&mut d);
        let stats = || {
            home.reading_stats::<PartCount>(next.shown().pin(), None)
                .unwrap()
        };
        let start = stats();
        demand(next.shown());
        let diff = stats().since(start);
        assert_eq!((diff.executions, diff.memo_hits), (0, 20));
    }
}

#[test]
fn a_display_resets_after_window_overflow_under_continuous_rights() {
    use super::live_frames::{install, offered};
    use worth_query_host::DisplayChange;
    let World { editor, viewer, .. } = configured(|c| c.live_capacity(std::num::NonZeroUsize::MIN));
    let mut d = viewer.live_display().unwrap();
    install(&mut d);
    insert(&editor, "one", 1);
    insert(&editor, "two", 2);
    assert!(matches!(offered(&mut d).change(), DisplayChange::Reset));
    assert!(d.shown().is_some());
}

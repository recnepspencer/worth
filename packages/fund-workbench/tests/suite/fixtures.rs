use fund_workbench::*;
use std::num::NonZeroU64;
use std::sync::Arc;
use worth_query_decl::{Ability, EntityRef, Label, Rights, ScopeKey, SpatialBox, Timestamp};
use worth_query_host::{
    ExecutionBudget, Grant, GrantTarget, Home, HomeId, Run, Session, SnapshotRead, MAIN,
};
use worth_query_open::{
    BirthKey, CursorKey, FsMedia, HomeBuilder, HomeConfig, ManualClock, MemoBudget, RamDisk,
    RamMedia,
};
pub(super) type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;
pub(super) type User = Session<FundProgram>;

pub(super) fn user(home: &Home<FundProgram>, name: &str, private: bool) -> Result<User> {
    let who = home.govern(|tx| tx.set_principal(name.as_bytes(), true))?.0;
    let mut abilities = vec![
        Ability::Read,
        Ability::Write,
        Ability::Merge,
        Ability::Delete,
        Ability::Approve,
    ];
    if private {
        abilities.push(Ability::ReadSensitive);
    }
    for (label, target) in [
        ("rows", GrantTarget::Scope(ScopeKey::DEFAULT)),
        ("branch", GrantTarget::Branch(MAIN)),
    ] {
        if label == "branch" {
            abilities.extend([Ability::Enter, Ability::Fork, Ability::Commit]);
        }
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(format!("{name}-{label}").as_bytes()),
                who,
                Rights::of(&abilities),
                target,
            ))
        })?;
    }
    Ok(home.session(who)?)
}
#[derive(Clone, Copy)]
pub(super) struct Market {
    pub(super) fund: EntityRef<Fund>,
    pub(super) desk: EntityRef<DeskAccount>,
    pub(super) buyer: EntityRef<DeskAccount>,
    pub(super) book: EntityRef<Book>,
}
pub(super) fn market(s: &User) -> Result<Market> {
    Ok(s.act(Run::fresh(s.principal(), OpenFund {}), |d, _| {
        let fund = d.insert(Fund {
            name: Label::new("Capital")?,
        })?;
        let desk = d.insert(Desk {
            kind: DeskKind::Trading,
            fund,
            name: Label::new("Alpha")?,
            alpha_cents: 500,
        })?;
        let buyer = d.insert(Desk {
            kind: DeskKind::Trading,
            fund,
            name: Label::new("Beta")?,
            alpha_cents: 0,
        })?;
        let desk = d.insert(DeskAccount { desk })?;
        let buyer = d.insert(DeskAccount { desk: buyer })?;
        let book = d.insert(Book {
            desk,
            limit_cents: 10_000,
            watch: SpatialBox::new([0., 90.], [30., 110.])?,
        })?;
        Ok(Market {
            fund,
            desk,
            buyer,
            book,
        })
    })?
    .executed()?
    .0)
}
pub(super) fn order(
    s: &User,
    desk: EntityRef<DeskAccount>,
    ticket: u64,
    value_cents: i64,
) -> Result<EntityRef<Trade>> {
    dated_order(s, desk, ticket, value_cents, "opening fill")
}
pub(super) fn dated_order(
    s: &User,
    desk: EntityRef<DeskAccount>,
    ticket: u64,
    value_cents: i64,
    note: &str,
) -> Result<EntityRef<Trade>> {
    Ok(s.act(Run::fresh(desk.id(), TradeOrder {}), |d, _| {
        let trade = d.insert(Trade {
            desk,
            rank: ticket,
            ticket,
            value_cents,
            allocation: Allocation::Fill,
            risk_bucket: SpatialBox::new([5., 98.], [20., 102.])?,
            note: Label::new(note)?,
            mark: 100,
        })?;
        d.relate::<Membership>(trade, desk)?;
        Ok(trade)
    })?
    .executed()?
    .0)
}
pub(super) fn budget() -> ExecutionBudget {
    ExecutionBudget::bounded(
        NonZeroU64::new(1_000_000).unwrap_or(NonZeroU64::MIN),
        NonZeroU64::new(16 << 20).unwrap_or(NonZeroU64::MIN),
    )
}

pub(super) fn quote(s: &User, m: &Market) -> Result<EntityRef<DealerQuote>> {
    Ok(s.act(Run::fresh(m.desk.id(), Allocate {}), |d, _| {
        d.insert(DealerQuote {
            desk: m.desk,
            currency: Label::new("EUR")?,
            fx_micros: 1_200_000,
            spread: 100,
            expires_at: Timestamp::from_unix_micros(9_000_000),
        })
    })?
    .executed()?
    .0)
}

/// An exclusively created directory per test process and world. Keep the
/// cursor secret outside the store and reload it on every open.
pub(super) struct Disk {
    path: std::path::PathBuf,
    pub(super) clock: Arc<ManualClock>,
}
impl Disk {
    pub(super) fn new(name: &str) -> Result<Self> {
        let path = std::env::temp_dir().join(format!("fund-{}-{name}", std::process::id()));
        std::fs::create_dir(&path)?;
        let disk = Self {
            path,
            clock: Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000))),
        };
        std::fs::write(disk.path.join("cursor"), [7; 32])?;
        Ok(disk)
    }
    pub(super) fn open(&self, memos: MemoBudget) -> Result<Home<FundProgram>> {
        let key = std::fs::read(self.path.join("cursor"))?
            .try_into()
            .map_err(|_| "cursor length")?;
        let config = HomeConfig::new(
            HomeId::from_bytes([1; 16]),
            self.clock.clone(),
            CursorKey::new(key),
        )
        // Paired worlds model the same Home with different private histories.
        .birth_key(BirthKey::new([19; 32]).ok_or("zero simulation birth key")?)
        .memo_budget(memos);
        Ok(install(HomeBuilder::new(
            FsMedia::open(self.path.join("home"))?,
            config,
        ))
        .open()?
        .0)
    }
}
impl Drop for Disk {
    fn drop(&mut self) {
        drop(std::fs::remove_dir_all(&self.path));
    }
}

pub(super) fn counterparty(home: &Home<FundProgram>, name: &str, m: &Market) -> Result<User> {
    let who = home.govern(|tx| tx.set_principal(name.as_bytes(), true))?.0;
    for (tag, target, rights) in [
        (
            "main",
            GrantTarget::Branch(MAIN),
            Rights::of(&[Ability::Enter, Ability::Read]),
        ),
        (
            "directory",
            GrantTarget::Entity(m.fund.id()),
            Rights::of(&[Ability::Read]),
        ),
        (
            "agency",
            GrantTarget::Entity(m.buyer.id()),
            Rights::of(&[Ability::Read]),
        ),
    ] {
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(format!("{name}-{tag}").as_bytes()),
                who,
                rights,
                target,
            ))
        })?;
    }
    Ok(home.session(who)?)
}

pub(super) fn hedge(s: &User, m: &Market, number: u64) -> Result<EntityRef<Hedge>> {
    let target_lot = lot_name(s, number)?;
    Ok(s.act(Run::fresh(m.buyer.id(), BookHedge {}), |d, _| {
        d.insert(
            NewHedge {
                buyer: m.buyer,
                desk: m.desk,
                target_lot,
            }
            .build()?,
        )
    })?
    .executed()?
    .0)
}

pub(super) fn lot_name(s: &User, number: u64) -> Result<worth_query_decl::NamedRef<LotNames>> {
    use worth_query_ops::PinnedSnapshotOpsExt;
    let pin = s.pin()?;
    for row in pin.query(Positions)?.rows() {
        let lot = row.id()?;
        if pin.row(lot)?.number == number {
            return Ok(pin.named::<LotNames>(lot)?);
        }
    }
    Err("missing position".into())
}

pub(super) fn allocate(s: &User, t: EntityRef<Trade>, allocation: Allocation) -> Result {
    s.act(Run::fresh(t.id(), TradeOrder {}), |d, _| {
        d.set(t, Trade::ALLOCATION, allocation)
    })?
    .executed()?;
    Ok(())
}

pub(super) fn reviewed(
    s: &User,
    period: EntityRef<AccountingPeriod>,
    net: i64,
    key: u8,
) -> Result<EntityRef<RiskSignoff>> {
    use worth_query_host::{
        Accepted, Acted, DisplayFrame, DisplayQuestion, JobEnd, JobStanding, RunKey, SnapshotRead,
        Standing,
    };
    let signoff = request_signoff(s, period)?;
    let mut screen = s.live_display()?;
    let DisplayFrame::Offered(offer) = screen.poll()? else {
        return Err("no risk offer".into());
    };
    let mut question = DisplayQuestion::<SignoffQuestion>::new();
    let mut prepared = None;
    question.want(offer.shown(), period, |ticket, basis, _| {
        prepared = Some((ticket, basis));
        Ok(())
    })?;
    let (ticket, basis) = prepared.ok_or("no signoff basis")?;
    question.finish(ticket, JobEnd::Answered(basis))?;
    assert_eq!(screen.accept(offer)?, Accepted::Shown);
    let shown = screen.shown().ok_or("missing reviewed head")?;
    let Some(JobStanding::Answered(basis)) = question.standing(shown)? else {
        return Err("missing review".into());
    };
    assert_eq!(basis.net_cents, net);
    let run = shown.pin().row(period)?.run;
    assert!(matches!(
        shown.pin().standing(run)?,
        Some(Standing::Current { .. })
    ));
    let key = RunKey::unbounded([key; 32]);
    sign(s, shown.head(), key, signoff)?.executed()?;
    assert!(matches!(
        sign(s, shown.head(), key, signoff)?,
        Acted::Replayed { .. }
    ));
    Ok(signoff)
}

pub(super) fn swap(s: &User, m: &Market) -> Result<EntityRef<FxSwap>> {
    Ok(s.act(Run::fresh(m.desk.id(), Swap {}), |d, _| {
        d.insert(FxSwap {
            desk: m.desk,
            number: 7,
            pay_cents: -900,
            receive_cents: 1000,
        })
    })?
    .executed()?
    .0)
}
pub(super) fn check_legs(s: &User, pay: i64, receive: i64) -> Result {
    let pin = s.pin()?;
    let legs = pin.query(Payments)?;
    let [leg] = legs.rows() else {
        return Err("expected a single swap payment".into());
    };
    let id = leg.id()?;
    let left = pin.row(id)?;
    let right = pin.row(left.counter)?;
    assert_eq!((left.cents, right.cents, right.counter), (pay, receive, id));
    Ok(())
}

pub(super) fn diamond(
    s: &User,
    m: &Market,
    q: EntityRef<DealerQuote>,
) -> Result<EntityRef<Portfolio>> {
    let leaf = s.pin()?.row(m.desk)?.desk;
    let ((root, l, r), _) = s
        .act(Run::fresh(m.fund.id(), OpenFund {}), |d, _| {
            let mut node = |name, kind| {
                d.insert(Desk {
                    kind,
                    fund: m.fund,
                    name: Label::new(name)?,
                    alpha_cents: 0,
                })
            };
            Ok((
                node("Fund", DeskKind::Fund)?,
                node("Growth", DeskKind::SubFund)?,
                node("Income", DeskKind::SubFund)?,
            ))
        })?
        .executed()?;
    Ok(s.act(Run::fresh(root.id(), Allocate {}), |d, _| {
        for (a, b) in [(root, l), (root, r), (l, leaf), (r, leaf)] {
            d.relate::<Owns>(a, b)?;
        }
        let portfolio = d.insert(Portfolio { root })?;
        d.relate::<Prices>(portfolio, q)?;
        Ok(portfolio)
    })?
    .executed()?
    .0)
}

pub(super) fn netting(s: &User, m: &Market) -> Result {
    let ((a, b, c), _) = s
        .act(Run::fresh(m.fund.id(), Net {}), |d, _| {
            let mut party = |name, grounded| {
                d.insert(Clearinghouse {
                    fund: m.fund,
                    name: Label::new(name)?,
                    grounded,
                })
            };
            let a = party("A", false)?;
            let b = party("B", false)?;
            let c = party("CCP", true)?;
            for (posted, received) in [(a, b), (b, c)] {
                d.insert(CollateralLink {
                    fund: m.fund,
                    posted,
                    received,
                    active: true,
                })?;
            }
            Ok((a, b, c))
        })?
        .executed()?;
    let pin = s.pin()?;
    let cluster = pin.component_of::<NettingCluster>(a)?.ok_or("no cluster")?;
    assert!(pin.component_of::<NettingCluster>(b)? == Some(cluster));
    assert!(pin.component_of::<NettingCluster>(c)?.is_none());
    assert_eq!(pin.output::<Counterparties>(&cluster)?, Some(2));
    Ok(())
}

pub(super) fn open_at(disk: &RamDisk, clock: Arc<ManualClock>) -> Result<Home<FundProgram>> {
    let config = HomeConfig::new(HomeId::from_bytes([1; 16]), clock, CursorKey::new([7; 32]));
    Ok(
        install(HomeBuilder::<FundProgram>::new(RamMedia::new(disk), config))
            .open()?
            .0,
    )
}

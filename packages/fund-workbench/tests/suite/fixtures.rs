use fund_workbench::*;
use std::num::NonZeroU64;
use std::sync::Arc;
use worth_query_decl::{
    Ability, BoundedVec, EntityRef, Label, Rights, ScopeKey, SpatialBox, Timestamp,
};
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
    let fund = EntityRef::new(
        s.act(Run::fresh(OpenFund {
            ops: BoundedVec::new(vec![OpenFundOp::CreateFund {
                name: Label::new("Capital")?,
            }])?,
        }))?
        .executed()?
        .0
        .into_iter()
        .next()
        .ok_or("missing fund")?,
    )?;
    let desks = s
        .act(Run::fresh(OpenFund {
            ops: BoundedVec::new(vec![
                OpenFundOp::AddDesk {
                    kind: DeskKind::Trading,
                    fund,
                    name: Label::new("Alpha")?,
                    alpha_cents: 500,
                },
                OpenFundOp::AddDesk {
                    kind: DeskKind::Trading,
                    fund,
                    name: Label::new("Beta")?,
                    alpha_cents: 0,
                },
            ])?,
        }))?
        .executed()?
        .0;
    let [d0, d1]: [_; 2] = desks.try_into().map_err(|_| "expected 2 desks")?;
    let (alpha_desk, beta_desk) = (EntityRef::new(d0)?, EntityRef::new(d1)?);
    let accts = s
        .act(Run::fresh(OpenFund {
            ops: BoundedVec::new(vec![
                OpenFundOp::CreateDeskAccount { desk: alpha_desk },
                OpenFundOp::CreateDeskAccount { desk: beta_desk },
            ])?,
        }))?
        .executed()?
        .0;
    let [a0, a1]: [_; 2] = accts.try_into().map_err(|_| "expected 2 accounts")?;
    let (desk, buyer) = (EntityRef::new(a0)?, EntityRef::new(a1)?);
    let book = EntityRef::new(
        s.act(Run::fresh(OpenFund {
            ops: BoundedVec::new(vec![OpenFundOp::CreateBook {
                desk,
                limit_cents: 10_000,
                watch: SpatialBox::new([0., 90.], [30., 110.])?,
            }])?,
        }))?
        .executed()?
        .0
        .into_iter()
        .next()
        .ok_or("missing book")?,
    )?;
    Ok(Market {
        fund,
        desk,
        buyer,
        book,
    })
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
    Ok(s.act(Run::fresh(TradeOrder {
        op: TradeOp::Book {
            desk,
            ticket,
            value_cents,
            allocation: Allocation::Fill,
            risk_bucket: SpatialBox::new([5., 98.], [20., 102.])?,
            note: Label::new(note)?,
            mark: 100,
        },
    }))?
    .executed()?
    .0
    .into_iter()
    .next()
    .ok_or("missing trade")?)
}
pub(super) fn budget() -> ExecutionBudget {
    ExecutionBudget::bounded(
        NonZeroU64::new(1_000_000).unwrap_or(NonZeroU64::MIN),
        NonZeroU64::new(16 << 20).unwrap_or(NonZeroU64::MIN),
    )
}

pub(super) fn quote(s: &User, m: &Market) -> Result<EntityRef<DealerQuote>> {
    Ok(EntityRef::new(
        s.act(Run::fresh(Allocate {
            ops: BoundedVec::new(vec![AllocateOp::AddQuote {
                desk: m.desk,
                currency: CurrencyCode::new("EUR")?,
                fx_micros: 1_200_000,
                spread: 100,
                expires_at: Timestamp::from_unix_micros(9_000_000),
            }])?,
        }))?
        .executed()?
        .0
        .into_iter()
        .next()
        .ok_or("missing quote")?,
    )?)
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
    Ok(s.act(Run::fresh(BookHedge {
        op: HedgeOp::Book {
            buyer: m.buyer,
            desk: m.desk,
            target_lot,
        },
    }))?
    .executed()?
    .0
    .ok_or("booked hedge")?)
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
    s.act(Run::fresh(TradeOrder {
        op: TradeOp::SetAllocation {
            trade: t,
            allocation,
        },
    }))?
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
    let mut question = DisplayQuestion::<FundProgram, SignoffQuestion>::new();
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
    Ok(s.act(Run::fresh(Swap {
        op: SwapOp::Create {
            desk: m.desk,
            number: 7,
            pay_cents: -900,
            receive_cents: 1000,
        },
    }))?
    .executed()?
    .0
    .ok_or("created swap")?)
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
    let nodes = s
        .act(Run::fresh(OpenFund {
            ops: BoundedVec::new(vec![
                OpenFundOp::AddDesk {
                    kind: DeskKind::Fund,
                    fund: m.fund,
                    name: Label::new("Fund")?,
                    alpha_cents: 0,
                },
                OpenFundOp::AddDesk {
                    kind: DeskKind::SubFund,
                    fund: m.fund,
                    name: Label::new("Growth")?,
                    alpha_cents: 0,
                },
                OpenFundOp::AddDesk {
                    kind: DeskKind::SubFund,
                    fund: m.fund,
                    name: Label::new("Income")?,
                    alpha_cents: 0,
                },
            ])?,
        }))?
        .executed()?
        .0;
    let [n0, n1, n2]: [_; 3] = nodes.try_into().map_err(|_| "expected 3 nodes")?;
    let (root, l, r) = (
        EntityRef::new(n0)?,
        EntityRef::new(n1)?,
        EntityRef::new(n2)?,
    );
    let portfolio = EntityRef::new(
        s.act(Run::fresh(Allocate {
            ops: BoundedVec::new(vec![
                AllocateOp::LinkOwns {
                    parent: root,
                    child: l,
                },
                AllocateOp::LinkOwns {
                    parent: root,
                    child: r,
                },
                AllocateOp::LinkOwns {
                    parent: l,
                    child: leaf,
                },
                AllocateOp::LinkOwns {
                    parent: r,
                    child: leaf,
                },
                AllocateOp::CreatePortfolio { root },
            ])?,
        }))?
        .executed()?
        .0
        .into_iter()
        .next()
        .ok_or("missing portfolio")?,
    )?;
    s.act(Run::fresh(Allocate {
        ops: BoundedVec::new(vec![AllocateOp::LinkPrice {
            portfolio,
            quote: q,
        }])?,
    }))?
    .executed()?;
    Ok(portfolio)
}

pub(super) fn netting(s: &User, m: &Market) -> Result {
    let parties = s
        .act(Run::fresh(Net {
            ops: BoundedVec::new(vec![
                NetOp::AddClearinghouse {
                    fund: m.fund,
                    name: Label::new("A")?,
                    grounded: false,
                },
                NetOp::AddClearinghouse {
                    fund: m.fund,
                    name: Label::new("B")?,
                    grounded: false,
                },
                NetOp::AddClearinghouse {
                    fund: m.fund,
                    name: Label::new("CCP")?,
                    grounded: true,
                },
            ])?,
        }))?
        .executed()?
        .0;
    let [p0, p1, p2]: [_; 3] = parties.try_into().map_err(|_| "expected 3 parties")?;
    let (a, b, c) = (
        EntityRef::new(p0)?,
        EntityRef::new(p1)?,
        EntityRef::new(p2)?,
    );
    s.act(Run::fresh(Net {
        ops: BoundedVec::new(vec![
            NetOp::AddLink {
                fund: m.fund,
                posted: a,
                received: b,
                active: true,
            },
            NetOp::AddLink {
                fund: m.fund,
                posted: b,
                received: c,
                active: true,
            },
        ])?,
    }))?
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

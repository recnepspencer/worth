//! Shuffle independent operations between causally ordered edits. The model
//! holds only authored amounts, never a WORTH query result or a running sum.
use super::{
    adversarial_invalidation_and_recovery::evict,
    books::real,
    external::{scenario, stale_completion, Custody},
    fixtures::*,
    s8_external_counterparty_twins::observations,
    value_at_risk::reference_losses,
};
use fund_workbench::*;
use std::{collections::BTreeMap, num::NonZeroUsize, time::Duration};
use worth_jobs::ReadPin;
use worth_query_decl::{BoundedVec, Label, Timestamp};
use worth_query_host::Reduced;
use worth_query_host::{LandingOutcome, QueryOptions, ReviewTarget, Run, SnapshotRead, Standing};
use worth_query_open::MemoBudget;
use worth_query_ops::{CheckVerdict, OpsReadinessExt};

struct Ledger {
    trades: BTreeMap<u64, i64>,
    split: Option<(u64, i64)>,
    pay: i64,
    receive: i64,
}
impl Ledger {
    fn net(&self) -> i64 {
        self.trades.values().sum()
    }
    fn verify(&self, s: &User, m: &Market, step: usize) -> Result {
        let mut expected = self.trades.clone();
        if let Some((ticket, first)) = self.split {
            let total = expected.remove(&ticket).ok_or("split absent")?;
            expected.insert(ticket + 1, first);
            expected.insert(ticket + 2, total - first);
        }
        let gross = expected.values().map(|v| i128::from(*v).abs()).sum();
        let net = self.net();
        let pin = s.pin()?;
        let mut actual = BTreeMap::new();
        for row in pin.query_with(Positions, QueryOptions::All)?.into_rows() {
            let lot = pin.row(row.id()?)?;
            if lot.desk == m.desk {
                assert!(actual.insert(lot.number, lot.value_cents).is_none());
            } else {
                assert_eq!((lot.desk, lot.number, lot.value_cents), (m.buyer, 1, 150));
            }
        }
        assert_eq!(actual, expected, "step {step}");
        assert_eq!(
            pin.output::<BookExposure>(m.book)?,
            Some(Exposure {
                net_cents: net,
                bucket_gross_cents: gross
            }),
            "step {step}"
        );
        let Reduced::Complete(nav) = pin.reduction::<DeskNav>(m.desk)? else {
            return Err("missing NAV".into());
        };
        assert_eq!(
            nav.total(),
            Some((expected.len().try_into()?, i128::from(net)))
        );
        assert_eq!(
            pin.check::<RiskLimitCheck>(m.book)?,
            if gross <= 10_000 {
                CheckVerdict::Pass
            } else {
                CheckVerdict::Fail
            }
        );
        check_legs(s, self.pay, self.receive)
    }
}

#[derive(Clone, Copy, Debug)]
enum Step {
    Trade,
    Hedge,
    Split,
    Consolidate,
    Cancel,
    Reinstate,
    Swap,
    Edit,
    Undo,
    Fork,
    Land,
    Expire,
    Refresh,
    Dispatch,
    Race,
    Complete,
    Sign,
    VoteA,
    VoteB,
    Freeze,
    FrozenEdit,
    Evict,
    Reopen,
    Twins,
}

struct Seed(u64);
impl Seed {
    fn draw(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 32
    }
    fn schedule(&mut self) -> Result<Vec<Step>> {
        use Step::*;
        let mut steps = vec![
            Trade,
            Hedge,
            Split,
            Consolidate,
            Cancel,
            Reinstate,
            Edit,
            Undo,
            Fork,
            Land,
            Expire,
            Refresh,
            Dispatch,
            Race,
            Dispatch,
            Complete,
            Sign,
            VoteA,
            VoteB,
            Freeze,
            FrozenEdit,
        ];
        // A swap, read or eviction may not become the tip between Edit
        // and Undo. Reopen only after outstanding worker attempts settle.
        for event in [
            Swap, Swap, Swap, Swap, Swap, Swap, Swap, Swap, Evict, Evict, Evict, Evict, Twins,
            Twins, Twins, Twins, Twins,
        ] {
            let at = 1 + usize::try_from(self.draw())? % steps.len();
            let at = if matches!(steps.get(at), Some(Undo)) {
                at + 1
            } else {
                at
            };
            steps.insert(at, event);
        }
        steps.extend([Reopen, Twins]);
        Ok(steps)
    }
}

#[test]
fn two_hundred_interleaved_operations_agree_with_fresh_ledgers() -> Result {
    use Step::*;
    let mut seed = Seed(0x5a1e_f00d);
    let disk = Disk::new("court")?;
    let tiny = || MemoBudget::entries(NonZeroUsize::MIN);
    let mut h = disk.open(tiny())?;
    let s = user(&h, "trader", true)?;
    let m = market(&s)?;
    order(&s, m.buyer, 1, 150)?;
    let outside = counterparty(&h, "broker", &m)?.principal();
    let twin = Disk::new("court-twin")?;
    let other = twin.open(tiny())?;
    let twin_desk = user(&other, "trader", true)?;
    let peer = market(&twin_desk)?;
    order(&twin_desk, peer.buyer, 1, 150)?;
    let broker = counterparty(&other, "broker", &peer)?;
    let peer_leaf = twin_desk.pin()?.row(peer.desk)?.desk;
    order(&twin_desk, peer.desk, 85, -7000)?;
    let leaf = s.pin()?.row(m.desk)?.desk;
    let trader = s.principal();
    let officer = user(&h, "risk", true)?.principal();
    let agent = user(&h, "agent", true)?.principal();
    let first = user(&h, "first", true)?.principal();
    let second = user(&h, "second", true)?.principal();
    let legs = swap(&s, &m)?;
    let q = quote(&s, &m)?;
    let portfolio = diamond(&s, &m, q)?;
    let model = scenario(&s, &m, 1000, 10)?;
    drop(s);
    let mut ledger = Ledger {
        trades: BTreeMap::new(),
        split: None,
        pay: -900,
        receive: 1000,
    };
    let mut key = None;
    let mut step = 0;
    for month in 1..=5_u8 {
        let mut custody = Some(Custody::open(&h, &mut key)?);
        let ticket = u64::from(month) * 10;
        let amount = i64::try_from(seed.draw() % 500)? + 200;
        let mut trade = None;
        let mut pick = None;
        let mut cancelled = None;
        let mut branch = None;
        let mut pending = None;
        let mut run = None;
        let mut period = None;
        let mut plan = None;
        let mut state = PeriodState::Open;
        for action in seed.schedule()? {
            step += 1;
            let s = h.session(trader)?;
            let current = || trade.ok_or("no trade");
            match action {
                Trade => {
                    trade = Some(order(&s, m.desk, ticket, amount)?);
                    ledger.trades.insert(ticket, amount);
                }
                Hedge => pick = Some(hedge(&s, &m, ticket)?),
                Split => {
                    let first = amount + 50;
                    allocate(
                        &s,
                        current()?,
                        Allocation::Split {
                            first: ticket + 1,
                            second: ticket + 2,
                            first_cents: first,
                        },
                    )?;
                    ledger.split = Some((ticket, first));
                }
                Consolidate => {
                    allocate(
                        &s,
                        current()?,
                        Allocation::Consolidate {
                            first: ticket + 1,
                            second: ticket + 2,
                        },
                    )?;
                    ledger.split = None;
                }
                Cancel => {
                    cancelled = Some(cancel_trade(&s, current()?)?);
                    ledger.trades.remove(&ticket);
                }
                Reinstate => {
                    reinstate_trade(&s, cancelled.take().ok_or("no cancellation")?)?;
                    ledger.trades.insert(ticket, amount);
                }
                Swap => {
                    ledger.pay = -i64::try_from(seed.draw() % 2000)?;
                    ledger.receive = i64::try_from(seed.draw() % 2000)?;
                    s.act(Run::fresh(fund_workbench::Swap {
                        op: SwapOp::Update {
                            swap: legs,
                            pay_cents: ledger.pay,
                            receive_cents: ledger.receive,
                        },
                    }))?
                    .executed()?;
                }
                Edit => {
                    stage_trade(&s, current()?, -12_000)?.adopt(None)?;
                    ledger.trades.insert(ticket, -12_000);
                }
                Undo => {
                    s.history().undo(&s.branch_head()?)?;
                    ledger.trades.insert(ticket, amount);
                }
                Fork => {
                    let fork = s.branches().create(&format!("scenario-{month}"))?;
                    let draft = h.session(trader)?;
                    draft.branches().switch(fork)?;
                    stage_trade(&draft, current()?, -amount)?.adopt(None)?;
                    branch = Some(fork);
                }
                Land => {
                    let review = s
                        .branches()
                        .review(ReviewTarget::Merge(branch.ok_or("no branch")?))?;
                    assert!(matches!(
                        review.commit(None, None)?,
                        LandingOutcome::Landed { .. }
                    ));
                    ledger.trades.insert(ticket, -amount);
                }
                Expire => {
                    let mut screen = ReadinessDisplay::new(&s, portfolio)?;
                    assert!(screen.poll()?.is_some());
                    disk.clock.advance(Duration::from_secs(8))?;
                    assert_eq!(screen.poll()?, None);
                    assert_eq!(s.pin()?.view(q)?.expires_at, h.clock()?);
                }
                Refresh => {
                    let deadline =
                        Timestamp::from_unix_micros(h.clock()?.unix_micros() + 8_000_000);
                    s.act(Run::fresh(Allocate {
                        ops: BoundedVec::new(vec![AllocateOp::SetQuoteExpiry {
                            quote: q,
                            expires_at: deadline,
                        }])?,
                    }))?
                    .executed()?;
                }
                Dispatch => {
                    let (row, _, frame) = custody.as_mut().ok_or("no service")?.dispatch(
                        &s,
                        &h.session(agent)?,
                        model,
                    )?;
                    assert!(matches!(s.pin()?.standing(row)?, Some(Standing::Open)));
                    pending = Some((row, frame));
                }
                Race => {
                    let (row, frame) = pending.take().ok_or("no attempt")?;
                    stale_completion(custody.as_ref().ok_or("no service")?, frame, || {
                        stage_trade(&s, current()?, amount + 1)?.adopt(None)?;
                        Ok(())
                    })?;
                    ledger.trades.insert(ticket, amount + 1);
                    assert!(matches!(
                        s.pin()?.standing(row)?,
                        Some(Standing::Retired { .. })
                    ));
                }
                Complete => {
                    let (row, frame) = pending.take().ok_or("no attempt")?;
                    custody.as_ref().ok_or("no service")?.complete(frame)?;
                    let p = s.pin()?;
                    let Some(Standing::Current { value: answer, .. }) = p.standing(row)? else {
                        return Err("no worker answer".into());
                    };
                    let losses = reference_losses(ledger.net(), 1000, &answer)?;
                    for (bucket, group) in losses.as_chunks::<100>().0.iter().enumerate() {
                        let bucket = u32::try_from(bucket)?;
                        let part = p.part::<VarScenarioSliceRow>(row, (10, bucket))?;
                        assert_eq!(
                            (part.horizon_days, part.quantile_bucket, part.path_count),
                            (10, bucket, 100)
                        );
                        assert_eq!(part.question, answer.question);
                        assert_eq!(
                            real(part.min_loss_cents)?,
                            *group.first().ok_or("empty bucket")?
                        );
                        assert_eq!(
                            real(part.max_loss_cents)?,
                            *group.last().ok_or("empty bucket")?
                        );
                        let total = group.iter().sum::<f64>();
                        assert_eq!(real(i64::try_from(part.total_loss_cents)?)?, total);
                        assert_eq!(
                            real(part.mean_loss_cents)?,
                            (total / 100.).round_ties_even()
                        );
                    }
                    run = Some(row);
                }
                Sign => {
                    let id = begin_period(
                        &s,
                        run.ok_or("no VaR")?,
                        q,
                        Label::new(&format!("month-{month}"))?,
                    )?;
                    let signoff = reviewed(&h.session(officer)?, id, ledger.net(), month)?;
                    period = Some(id);
                    plan = Some(s.review_action(CloseAccountingPeriod {
                        period: id,
                        signoff,
                    })?);
                }
                VoteA | VoteB => {
                    let proposal = plan.as_ref().ok_or("no case")?.proposal();
                    let a = matches!(action, VoteA);
                    h.session(if a { first } else { second })?
                        .branches()
                        .approve(proposal)?;
                    let readiness = s.branches().approval_readiness(proposal)?;
                    let progress = readiness.details();
                    let [(_, votes)] = progress.approvals.as_slice() else {
                        return Err("missing votes".into());
                    };
                    assert_eq!(votes.met(), !a);
                }
                Freeze => {
                    state = PeriodState::Closed;
                    close_period(&s, plan.as_ref().ok_or("no approvals")?)?.executed()?;
                }
                FrozenEdit => {
                    let id = period.ok_or("missing period")?;
                    assert!(matches!(
                        s.act(Run::fresh(RenamePeriod {
                            period: id,
                            name: Label::new("new")?,
                        })),
                        Err(ref err) if err.code() == "REL_FROZEN"
                    ));
                }
                Evict => evict(&h, &s, model, current()?)?,
                Reopen => {
                    drop((s, custody.take(), h));
                    h = disk.open(tiny())?;
                }
                Twins => {
                    assert_eq!(
                        observations(&h.session(outside)?, &m, leaf)?,
                        observations(&broker, &peer, peer_leaf)?,
                        "step {step}"
                    );
                }
            }
            let reader = h.session(trader)?;
            ledger.verify(&reader, &m, step)?;
            if let Some(id) = pick {
                use worth_query_host::Followed;
                let actual = reader
                    .pin()?
                    .followed(id, fund_workbench::Hedge::TARGET_LOT)?;
                let correct = if ledger.split.is_some() {
                    matches!(&actual, Followed::Broken { candidates } if candidates.len() == 2)
                } else if !ledger.trades.contains_key(&ticket) {
                    matches!(actual, Followed::Retired)
                } else {
                    matches!(actual, Followed::Live(_))
                };
                assert!(correct, "step {step} {action:?}: {actual:?}");
            }
            if let Some(id) = period {
                assert_eq!(reader.pin()?.row(id)?.state, state, "step {step}");
            }
        }
    }
    assert_eq!(step, 200);
    Ok(())
}

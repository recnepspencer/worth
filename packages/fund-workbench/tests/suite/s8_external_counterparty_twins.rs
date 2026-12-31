use super::{
    external::{scenario, stale_completion, Custody},
    fixtures::*,
};
use fund_workbench::*;
use std::time::Duration;
use worth_jobs::Error as JobError;
use worth_query_decl::{Ability, BoundedVec, EntityId, EntityRef, Rights, SpatialBox, Timestamp};
use worth_query_host::{
    Accepted, DisplayChange, DisplayFrame, Grant, GrantTarget, LiveDisplay, QueryOptions, Run,
    SnapshotRead, Standing,
};
use worth_query_host::{Disclosed, Reduced};
use worth_query_ops::encode_column;
use worth_query_ops::{CancellationSource, PinnedSnapshotOpsExt};

/// Compare WORTH encodings and the actual ledger returned to the caller.
/// Include a disclosed position so an empty result cannot pass as privacy.
pub(super) fn observations(s: &User, m: &Market, leaf: EntityRef<Desk>) -> Result<Vec<u8>> {
    let pin = s.pin()?;
    let nav = pin.reduction::<DeskNav>(m.desk)?;
    assert!(matches!(nav, Reduced::Undisclosed));
    let (fold, work) = pin
        .compute_job(budget(), CancellationSource::new().token())?
        .run(|j| j.fold::<LookThroughExposure>(leaf))?;
    assert!(matches!(fold, Reduced::Undisclosed));
    let mut bytes = encode_column(&nav)?.into_vec();
    bytes.extend(encode_column(&fold)?.as_bytes());
    for n in [
        work.work_units(),
        work.span_units(),
        work.charged_bytes().get(),
    ] {
        bytes.extend(n.to_le_bytes());
    }
    let visible = pin.query_with(Positions, QueryOptions::All)?.into_rows();
    assert_eq!(visible.len(), 1);
    for row in visible {
        let id = row.id()?;
        let lot = pin.row(id)?;
        assert_eq!((lot.desk, lot.number, lot.value_cents), (m.buyer, 1, 150));
        bytes.extend(id.id().to_le_bytes());
        bytes.extend(encode_column(&(lot.number, lot.value_cents))?.as_bytes());
    }
    Ok(bytes)
}

fn sample(
    screen: &mut LiveDisplay<FundProgram>,
    q: EntityRef<DealerQuote>,
    out: &mut Vec<u8>,
) -> Result<bool> {
    let mut offered = false;
    match screen.poll()? {
        DisplayFrame::Offered(offer) => {
            if let DisplayChange::Step { rows, edges, .. } = offer.change() {
                assert!(rows.is_empty() && edges.is_empty());
            }
            let view = offer.shown().pin().view(q)?;
            out.extend(encode_column(&(view.fx_micros, view.expires_at))?.as_bytes());
            assert_eq!(screen.accept(offer)?, Accepted::Shown);
            out.push(1);
            offered = true;
        }
        DisplayFrame::Quiet => out.push(0),
        DisplayFrame::Pending { .. } | DisplayFrame::Withdrawn => {
            return Err("unexpected display state".into())
        }
    }
    out.extend(encode_column(&screen.next_wake()?)?.as_bytes());
    Ok(offered)
}

fn world(alternate: bool) -> Result<Vec<Vec<u8>>> {
    let disk = Disk::new(if alternate { "private-b" } else { "private-a" })?;
    let home = disk.open(Default::default())?;
    let desk = user(&home, "desk", true)?;
    let internal = user(&home, "workload", true)?;
    let m = market(&desk)?;
    let leaf = desk.pin()?.row(m.desk)?.desk;
    let public = order(&desk, m.buyer, 1, 150)?;
    let book = EntityRef::new(
        desk.act(Run::fresh(OpenFund {
            ops: BoundedVec::new(vec![OpenFundOp::CreateBook {
                desk: m.buyer,
                limit_cents: 5000,
                watch: SpatialBox::new([0., 90.], [30., 110.])?,
            }])?,
        }))?
        .executed()?
        .0
        .into_iter()
        .next()
        .ok_or("missing book")?,
    )?;
    let agency = Market {
        book,
        desk: m.buyer,
        ..m
    };
    let visible = quote(&desk, &agency)?;
    let public_model = scenario(&desk, &agency, 1000, 10)?;
    // Establish every public identity before the private histories diverge.
    let partner = EntityRef::<LimitedPartner>::new(
        desk.act(Run::fresh(OpenFund {
            ops: BoundedVec::new(vec![
                OpenFundOp::SetDeskAlpha {
                    desk: leaf,
                    alpha_cents: if alternate { -9500 } else { 350 },
                },
                OpenFundOp::AddLp {
                    fund: m.fund,
                    management_fee_bps: if alternate { 175 } else { 30 },
                },
            ])?,
        }))?
        .executed()?
        .0
        .into_iter()
        .next()
        .ok_or("missing partner")?,
    )?;
    let amount = if alternate { 8600 } else { -400 };
    let private = order(&desk, m.desk, 5, amount)?;
    let hidden = quote(&desk, &m)?;
    desk.act(Run::fresh(Allocate {
        ops: BoundedVec::new(vec![
            AllocateOp::SetQuoteSpread {
                quote: hidden,
                spread: if alternate { 250 } else { 25 },
            },
            AllocateOp::SetQuoteExpiry {
                quote: hidden,
                expires_at: Timestamp::from_unix_micros(if alternate {
                    4_000_000
                } else {
                    2_000_000
                }),
            },
        ])?,
    }))?
    .executed()?;
    let mut c = Custody::open(&home, &mut None)?;
    let (run, id, frame) = c.dispatch(
        &desk,
        &internal,
        scenario(&desk, &m, if alternate { 2000 } else { 1000 }, 10)?,
    )?;
    c.complete(frame)?;
    assert!(
        matches!(desk.pin()?.standing(run)?,Some(Standing::Current { value: v, .. }) if v.sensitivities.first().is_some_and(|f|f.delta_cents==amount))
    );
    let internal_pin = desk.pin()?;
    assert_eq!(
        internal_pin.view(partner)?.management_fee_bps,
        Disclosed::Present(if alternate { 175 } else { 30 })
    );
    assert_eq!(
        internal_pin.view(hidden)?.spread,
        Disclosed::Present(if alternate { 250 } else { 25 })
    );
    if alternate {
        // Change cardinality as well as private amounts.
        order(&desk, m.desk, 6, -200)?;
        let (extra, _, frame) = c.dispatch(&desk, &internal, scenario(&desk, &m, 1000, 5)?)?;
        c.complete(frame)?;
        assert!(matches!(
            desk.pin()?.standing(extra)?,
            Some(Standing::Current { .. })
        ));
    }
    let mut transcripts = Vec::new();
    let mut screens = Vec::new();
    for name in ["external prime broker", "external risk vendor"] {
        let viewer = counterparty(&home, name, &m)?;
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(name.as_bytes()),
                viewer.principal(),
                Rights::of(&[Ability::Read]),
                GrantTarget::Entity(public_model.id()),
            ))
        })?;
        let pin = viewer.pin()?;
        assert_eq!(pin.view(leaf)?.alpha_cents, Disclosed::Withheld);
        assert_eq!(pin.view(partner)?.management_fee_bps, Disclosed::Withheld);
        assert!(!pin.exists(hidden)? && !pin.exists(private)? && pin.standing(run)?.is_none());
        let mut out = observations(&viewer, &m, leaf)?;
        out.extend(partner.id().to_le_bytes());
        out.extend(visible.id().to_le_bytes());
        let unknown = c.jobs.status(&viewer, id).err().ok_or("leaked job")?;
        assert!(matches!(unknown, JobError::UnknownJob));
        out.extend(unknown.to_string().as_bytes());
        // The assigned workload sees only the agency mandate. Retire it
        // between upload and completion using a public agency correction.
        let (_, _, frame) = c.dispatch(&desk, &viewer, public_model)?;
        let body = stale_completion(&c, frame, || {
            stage_trade(&desk, public, 151)?.adopt(None)?;
            stage_trade(&desk, public, 150)?.adopt(None)?;
            Ok(())
        })?;
        out.extend(body);
        transcripts.push(out);
        screens.push(viewer.live_display()?);
    }
    for (screen, out) in screens.iter_mut().zip(&mut transcripts) {
        assert!(sample(screen, visible, out)?);
        assert_eq!(
            screen.next_wake()?,
            Some(Timestamp::from_unix_micros(9_000_000))
        );
    }
    // A broad branch notice may trigger a new offer. No private delta
    // or earlier private deadline may accompany it.
    desk.act(Run::fresh(Allocate {
        ops: BoundedVec::new(vec![AllocateOp::SetQuoteSpread {
            quote: hidden,
            spread: if alternate { 300 } else { 15 },
        }])?,
    }))?
    .executed()?;
    for (screen, out) in screens.iter_mut().zip(&mut transcripts) {
        sample(screen, visible, out)?;
        assert_eq!(
            screen.next_wake()?,
            Some(Timestamp::from_unix_micros(9_000_000))
        );
    }
    for seconds in [1, 2, 5] {
        disk.clock.advance(Duration::from_secs(seconds))?;
        for (screen, out) in screens.iter_mut().zip(&mut transcripts) {
            assert_eq!(sample(screen, visible, out)?, seconds == 5);
            if seconds == 5 {
                assert_eq!(screen.next_wake()?, None);
            }
        }
    }
    Ok(transcripts)
}
#[test]
fn broker_and_vendor_cannot_distinguish_private_books_fees_quotes_or_jobs() -> Result {
    assert_eq!(world(false)?, world(true)?);
    Ok(())
}

// A different ordering from the shared-position test above. The issued
// trade itself is identical. Compare the identifiers the public query
// returns, including the holder of the newly emitted lot.
fn public_birth(name: &str, alpha: i64, fee: u32) -> Result<(EntityId, [EntityId; 2])> {
    let disk = Disk::new(name)?;
    let home = disk.open(Default::default())?;
    let desk = user(&home, "desk", true)?;
    let m = market(&desk)?;
    let leaf = desk.pin()?.row(m.desk)?.desk;
    let partner = EntityRef::<LimitedPartner>::new(
        desk.act(Run::fresh(OpenFund {
            ops: BoundedVec::new(vec![
                OpenFundOp::SetDeskAlpha {
                    desk: leaf,
                    alpha_cents: alpha,
                },
                OpenFundOp::AddLp {
                    fund: m.fund,
                    management_fee_bps: fee,
                },
            ])?,
        }))?
        .executed()?
        .0
        .into_iter()
        .next()
        .ok_or("missing partner")?,
    )?;
    let trade = order(&desk, m.buyer, 1, 150)?;
    let visible_lot = |role| -> Result<EntityId> {
        let p = counterparty(&home, role, &m)?.pin()?;
        assert_eq!(p.view(leaf)?.alpha_cents, Disclosed::Withheld);
        assert_eq!(p.view(partner)?.management_fee_bps, Disclosed::Withheld);
        assert_eq!(p.row(trade)?.value_cents, 150);
        let positions = p.query_with(Positions, QueryOptions::All)?.into_rows();
        let [row] = positions.as_slice() else {
            return Err("expected one agency position".into());
        };
        let visible = row.id()?;
        let lot = p.row(visible)?;
        assert_eq!((lot.desk, lot.number, lot.value_cents), (m.buyer, 1, 150));
        Ok(visible.id())
    };
    Ok((
        trade.id(),
        [visible_lot("prime broker")?, visible_lot("risk vendor")?],
    ))
}

#[test]
fn a_private_fee_or_alpha_change_cannot_change_the_next_public_lot_id() -> Result {
    let baseline = public_birth("baseline", 350, 30)?;
    assert_eq!(baseline, public_birth("control", 350, 30)?);
    let fee = public_birth("fee", 350, 175)?;
    let alpha = public_birth("alpha", -9500, 30)?;
    assert_eq!((fee.0, alpha.0), (baseline.0, baseline.0));
    assert_eq!(
        [fee.1, alpha.1],
        [baseline.1, baseline.1],
        "public Positions IDs by role after changing only withheld fees or alpha"
    );
    Ok(())
}

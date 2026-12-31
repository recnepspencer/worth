//! Effect-ledger-backed jobs, immediate reply confirmation past probe
//! exhaustion, worker error forwarding, and single-commit intake landing
//! atomicity across injected crash sweeps.
mod boundaries;
mod intake_ownership;
mod missing_correlation;
mod recovery;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use std::time::Duration;

use worth_jobs::{
    Error, HybridWebhookVerifier, IntakeDisposition, JobOptions, JobStatus, OutboundSigner,
    OutboundWebhooks, WebhookAdmission, WebhookConfig,
};
use worth_query_host::{HomeId, Run, MAIN};
use worth_query_ops::EffectState;
use worth_query_ops::{DriverOutcome, EffectDisposition};
use worth_sso::HybridSigningKey;
use worth_store::{FaultEffect, FaultPlan, MediaOp};

use super::staging_world::{Import, Staging, BULK};
use super::webhook_world::{
    binding, Notify, Partner, PartnerAck, ShipmentNotice, Test as WebhookTest,
    World as WebhookWorld,
};
use super::world::{Render, Test, World, LEASE};

fn emit_notice(w: &WebhookWorld, order: u64) -> WebhookTest {
    let session = w.home.session(w.people.partner)?;
    session
        .try_act::<_, _, Error>(Run::fresh(w.people.partner, Notify {}), |d, _| {
            Ok(d.send(&ShipmentNotice { order })?)
        })?
        .executed()?;
    Ok(())
}

fn emit_ack(w: &WebhookWorld, effect: u64, event: [u8; 32]) -> WebhookTest {
    let session = w.home.session(w.people.partner)?;
    session
        .try_act::<_, _, Error>(Run::fresh(w.people.partner, Notify {}), |d, _| {
            Ok(d.send(&PartnerAck { effect, event })?)
        })?
        .executed()?;
    Ok(())
}

fn signing_key(w: &WebhookWorld, label: &'static str) -> WebhookTest<HybridSigningKey> {
    Ok(HybridSigningKey::create(&w.kms, binding(&w.scope, label))?.0)
}

#[test]
fn webhook_reply_after_probe_exhaustion_is_admitted_and_confirmed_immediately() -> WebhookTest {
    let (a, b) = (
        WebhookWorld::new()?,
        WebhookWorld::at(HomeId::from_bytes([58; 16]))?,
    );
    let (key_a, key_b) = (signing_key(&a, "exhaust-a")?, signing_key(&b, "exhaust-b")?);
    let notices = OutboundWebhooks::new(&a.ingress, OutboundSigner::new(key_a));
    let replies = a.ingress.mount::<Partner, _>(
        WebhookConfig::new(
            HybridWebhookVerifier::new(key_b.verifying_key().clone()),
            a.people.partner,
        ),
        WebhookAdmission::new(|_, _| Ok(())),
    )?;
    let (sent_tx, sent_rx) = std::sync::mpsc::channel();
    let worker = notices.serve::<ShipmentNotice>(
        worth_query_ops::HomeWorkerBuilder::new(&a.home),
        move |signed| {
            sent_tx.send(signed).map_err(|_| Error::InvalidConfig)?;
            Ok(DriverOutcome::Uncertain)
        },
    );
    let mut a_worker = replies.serve(worker).build()?;

    emit_notice(&a, 42)?;
    a_worker.drain_due()?;
    let notice = sent_rx.try_recv()?;

    // Exhaust all 32 default probes while no reply has arrived yet.
    for _ in 0..64 {
        if worth_query_ops::OpsHome::new(&a.home)
            .effect(notice.effect)?
            .disposition()
            == EffectDisposition::ProbeExhausted
        {
            break;
        }
        let now = a.home.clock()?;
        let due = worth_query_ops::OpsHome::new(&a.home).next_effect_due()?;
        let step = due
            .and_then(|at| at.unix_micros().checked_sub(now.unix_micros()))
            .and_then(|us| u64::try_from(us).ok())
            .map(Duration::from_micros)
            .unwrap_or(Duration::from_secs(60));
        a.clock.advance(step.max(Duration::from_secs(1)))?;
        a_worker.drain_due()?;
    }
    let parked = worth_query_ops::OpsHome::new(&a.home).effect(notice.effect)?;
    assert_eq!(parked.disposition(), EffectDisposition::ProbeExhausted);
    assert_eq!(parked.state(), EffectState::Uncertain);

    // Now the partner sends the signed reply after probe exhaustion (with synced wall clocks).
    let delta_us = a
        .home
        .clock()?
        .unix_micros()
        .saturating_sub(b.home.clock()?.unix_micros());
    if delta_us > 0 {
        b.clock
            .advance(Duration::from_micros(u64::try_from(delta_us)?))?;
    }
    let acks = OutboundWebhooks::new(&b.ingress, OutboundSigner::new(key_b));
    let (b_tx, b_rx) = std::sync::mpsc::channel();
    let b_worker = acks.serve::<PartnerAck>(
        worth_query_ops::HomeWorkerBuilder::new(&b.home),
        move |signed| {
            b_tx.send(signed).map_err(|_| Error::InvalidConfig)?;
            Ok(DriverOutcome::Accepted)
        },
    );
    emit_ack(&b, notice.effect, notice.event)?;
    b_worker.build()?.drain_due()?;
    let reply = b_rx.try_recv()?;

    replies.receive(&reply.headers, &reply.body)?;
    // One admission drain (no further probe cycle!) confirms the parked effect immediately.
    a_worker.drain_due()?;
    assert_eq!(
        worth_query_ops::OpsHome::new(&a.home)
            .effect(notice.effect)?
            .state(),
        EffectState::Completed
    );
    Ok(())
}

#[test]
fn job_with_custom_max_attempts_sends_ten_times_and_parks_in_dead_letters() -> Test {
    let w = World::new()?;
    let (mut worker, leases) = w.worker()?;
    let opts = JobOptions {
        authority: w.workload(),
        timeout: LEASE,
        max_attempts: 10,
    };
    let job = w.request_with(77, opts)?;

    let mut sends = 0u32;
    for _ in 0..40 {
        worker.drain_due()?;
        while leases.try_recv().is_ok() {
            sends += 1;
        }
        let dead = worth_query_ops::OpsHome::new(&w.home).dead_letters(None, 16)?;
        if !dead.is_empty() {
            break;
        }
        let now = w.home.clock()?;
        let wait = worker.wake_in(now).unwrap_or(Duration::from_secs(60));
        w.clock.advance(wait.max(LEASE + Duration::from_secs(1)))?;
    }
    assert_eq!(sends, 10, "per-effect max_sends overrode home default of 5");
    let dead = worth_query_ops::OpsHome::new(&w.home).dead_letters(None, 16)?;
    assert_eq!(dead.len(), 1);
    let record = dead.first().ok_or("dead letter record")?;
    assert_eq!(record.disposition(), EffectDisposition::SendsExhausted);
    assert_eq!(record.sends(), 10);
    assert_eq!(record.intent().max_sends, Some(10));
    let _ = job;
    Ok(())
}

#[test]
fn worker_effect_handler_error_forwards_to_on_error_callback() -> Test {
    let w = World::new()?;
    let errors = Arc::new(AtomicUsize::new(0));
    let observed = errors.clone();
    let mut worker = w
        .jobs
        .serve::<Render>(
            worth_query_ops::HomeWorkerBuilder::new(&w.home),
            move |_| Err(Error::InvalidConfig),
        )?
        .on_error(move |_| {
            observed.fetch_add(1, Ordering::SeqCst);
        })
        .build()?;
    let _ = w.request(9, w.workload())?;
    worker.drain_due()?;
    assert!(
        errors.load(Ordering::SeqCst) >= 1,
        "handler error must reach HomeWorkerBuilder::on_error"
    );
    Ok(())
}

#[test]
fn crash_at_every_sync_of_intake_landing_leaves_zero_stranded_open_intakes() -> Test {
    let mut k = 0u64;
    let mut cut_during_land = 0usize;
    loop {
        k += 1;
        let plan = FaultPlan::crash_at(MediaOp::Sync, k, FaultEffect::CrashBefore);
        let Ok(s) = Staging::crashing(plan) else {
            continue;
        };
        let Ok(lease) = s.imported::<Import>(&[1]).map(|mut l| l.remove(0)) else {
            continue;
        };
        let job = s.job(&lease)?;
        if s.complete::<Import>(&lease, 42).is_err() {
            continue;
        }
        let Ok(JobStatus::Quarantined { branch, .. }) = s.status(job) else {
            continue;
        };
        let Ok(lead) = s.session(s.lead) else {
            continue;
        };
        let intakes = s.w.jobs.intakes();
        let landed = intakes
            .preview_land(&lead, branch)
            .and_then(|review| intakes.land(BULK, &lead, review, None));
        if landed.is_ok() {
            let status = s.status(job)?;
            assert!(
                matches!(
                    status,
                    JobStatus::IntakeSettled {
                        disposition: IntakeDisposition::Landed { .. },
                        ..
                    }
                ),
                "clean land transitions job to IntakeSettled::Landed, got {status:?}"
            );
            assert!(s.open(BULK)?.is_empty());
            break;
        }
        cut_during_land += 1;
        let reopened = s.reopen()?;
        let on_main = reopened.pages_on(MAIN)?;
        let open = reopened.open(BULK)?;
        if on_main == [42] {
            assert!(
                open.is_empty(),
                "crash at sync {k}: merge landed on MAIN but intake branch remained open: {open:?}"
            );
            let status = reopened.status(job)?;
            assert!(
                matches!(
                    status,
                    JobStatus::IntakeSettled {
                        disposition: IntakeDisposition::Landed { intake_id, .. },
                        ..
                    } if intake_id == branch
                ),
                "crash at sync {k}: merge landed without atomic IntakeSettled::Landed: {status:?}"
            );
        } else {
            assert_eq!(on_main, Vec::<u32>::new(), "crash at sync {k}");
            assert_eq!(
                open,
                vec![branch],
                "crash at sync {k}: intake stays open for retry"
            );
            assert!(
                matches!(reopened.status(job)?, JobStatus::Quarantined { branch: b, .. } if b == branch),
                "crash at sync {k}: unlanded job must remain Quarantined"
            );
            let lead = reopened.session(reopened.lead)?;
            reopened.w.jobs.intakes().land(
                BULK,
                &lead,
                reopened.w.jobs.intakes().preview_land(&lead, branch)?,
                None,
            )?;
            assert_eq!(reopened.pages_on(MAIN)?, vec![42]);
            assert!(reopened.open(BULK)?.is_empty());
            assert!(matches!(
                reopened.status(job)?,
                JobStatus::IntakeSettled {
                    disposition: IntakeDisposition::Landed { intake_id, .. },
                    ..
                } if intake_id == branch
            ));
        }
    }
    assert!(
        cut_during_land > 0,
        "fault sweep must inject at least one crash inside Intakes::land"
    );
    Ok(())
}

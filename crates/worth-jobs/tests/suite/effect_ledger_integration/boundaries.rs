//! Adversarial regression tests for atomic intake rejection, cross-Home
//! rejection spoofing, reply confirmation crash recovery, and dead-letter
//! cancellation fencing.
use std::time::Duration;

use worth_jobs::{
    Error, HybridWebhookVerifier, IntakeDisposition, JobOptions, JobStatus, OutboundSigner,
    OutboundWebhooks, WebhookAdmission, WebhookConfig,
};
use worth_query_decl::{Ability, Rights};
use worth_query_host::{Grant, GrantTarget, HomeId};
use worth_query_ops::EffectState;
use worth_query_ops::{DriverOutcome, EffectDisposition};
use worth_store::{FaultEffect, FaultPlan, MediaOp};

use super::{emit_ack, emit_notice, signing_key};
use crate::suite::staging_world::{Import, Staging, BULK};
use crate::suite::webhook_world::{
    Partner, PartnerAck, ShipmentNotice, Test as WebhookTest, World as WebhookWorld,
};
use crate::suite::world::{Test, World, LEASE};

#[test]
fn crash_at_every_sync_of_intake_rejection_settles_disposition_atomically() -> Test {
    let mut k = 0u64;
    let mut cut_during_reject = 0usize;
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
        let rejected = s.w.jobs.intakes().reject(BULK, &lead, branch);
        if rejected.is_ok() {
            assert!(s.open(BULK)?.is_empty());
            assert!(matches!(
                s.status(job)?,
                JobStatus::IntakeSettled {
                    disposition: IntakeDisposition::Rejected { intake_id },
                    ..
                } if intake_id == branch
            ));
            break;
        }
        cut_during_reject += 1;
        let reopened = s.reopen()?;
        let open = reopened.open(BULK)?;
        let status = reopened.status(job)?;
        if open.is_empty() {
            assert!(
                matches!(
                    status,
                    JobStatus::IntakeSettled {
                        disposition: IntakeDisposition::Rejected { intake_id },
                        ..
                    } if intake_id == branch
                ),
                "crash at sync {k}: intake closed without atomic Rejected disposition: {status:?}"
            );
        } else {
            assert_eq!(open, vec![branch], "crash at sync {k}");
            assert!(
                matches!(status, JobStatus::Quarantined { branch: b, .. } if b == branch),
                "crash at sync {k}: open intake must remain Quarantined: {status:?}"
            );
        }
    }
    assert!(
        cut_during_reject > 0,
        "fault sweep must inject at least one crash inside Intakes::reject"
    );
    Ok(())
}

#[test]
fn cross_home_reviewer_cannot_spoof_intake_rejection_by_branch_name() -> Test {
    let a = Staging::new()?;
    let b = Staging::new()?;
    let lease = a.imported::<Import>(&[1])?.remove(0);
    let job = a.job(&lease)?;
    a.complete::<Import>(&lease, 9)?;
    let JobStatus::Quarantined { branch, .. } = a.status(job)? else {
        return Err("expected quarantined job on home A".into());
    };
    let open_a = a.w.jobs.intakes().open_intakes(BULK)?;
    let (intake_name, _) = open_a
        .iter()
        .find(|(_, id)| *id == branch)
        .ok_or("open intake name on home A")?
        .clone();

    // Home B creates a same-named branch and grants its reviewer Delete on it.
    b.w.home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"decoy-fork"),
            b.lead,
            Rights::of(&[Ability::Enter, Ability::Read, Ability::Fork]),
            GrantTarget::Branch(worth_query_host::MAIN),
        ))
    })?;
    let reviewer_b = b.session(b.lead)?;
    let decoy = reviewer_b.branches().create(&intake_name)?;
    b.w.home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"decoy-delete"),
            b.lead,
            Rights::of(&[Ability::Enter, Ability::Delete]),
            GrantTarget::Branch(decoy),
        ))
    })?;

    // Cross-Home rejection MUST fail with UnknownIntake and touch neither Home!
    let err = a.w.jobs.intakes().reject(BULK, &reviewer_b, branch);
    assert!(
        matches!(err, Err(Error::UnknownIntake)),
        "expected UnknownIntake on cross-Home rejection, got {err:?}"
    );
    assert_eq!(a.open(BULK)?, vec![branch]);
    assert!(matches!(
        a.status(job)?,
        JobStatus::Quarantined { branch: b_id, .. } if b_id == branch
    ));
    assert_eq!(reviewer_b.branches().lookup(&intake_name)?, decoy);
    Ok(())
}

#[test]
fn cancelling_a_send_exhausted_dead_lettered_job_refuses_and_preserves_dead_letter_status() -> Test
{
    let w = World::new()?;
    let (mut worker, leases) = w.worker()?;
    let opts = JobOptions {
        authority: w.workload(),
        timeout: LEASE,
        max_attempts: 2,
    };
    let job = w.request_with(99, opts)?;
    for _ in 0..16 {
        worker.drain_due()?;
        while leases.try_recv().is_ok() {}
        if matches!(
            w.jobs.status(&w.home.session(w.people.ana)?, job)?,
            JobStatus::DeadLettered { .. }
        ) {
            break;
        }
        let now = w.home.clock()?;
        let wait = worker.wake_in(now).unwrap_or(Duration::from_secs(60));
        w.clock.advance(wait.max(LEASE + Duration::from_secs(1)))?;
    }
    let JobStatus::DeadLettered { effect_id } =
        w.jobs.status(&w.home.session(w.people.ana)?, job)?
    else {
        return Err("expected dead-lettered job after exhausting max_attempts".into());
    };
    let cancel = w.jobs.cancel(w.people.ana, job);
    assert!(
        matches!(cancel, Err(Error::JobEnded)),
        "cancelling a dead-lettered job must fail with JobEnded, got {cancel:?}"
    );
    assert_eq!(
        w.jobs.status(&w.home.session(w.people.ana)?, job)?,
        JobStatus::DeadLettered { effect_id }
    );
    Ok(())
}

#[test]
fn reply_admission_reconcile_recovers_confirmation_after_crash_on_probe_exhausted_effect(
) -> WebhookTest {
    let mut hit_stranded_window = false;
    for sync_cut in 1..=8u64 {
        let (a, b) = (
            WebhookWorld::new()?,
            WebhookWorld::at(HomeId::from_bytes([59; 16]))?,
        );
        let (key_a, key_b) = (signing_key(&a, "rec-a")?, signing_key(&b, "rec-b")?);
        let partner_verifying = key_b.verifying_key().clone();
        let notices = OutboundWebhooks::new(&a.ingress, OutboundSigner::new(key_a));
        let replies = a.ingress.mount::<Partner, _>(
            WebhookConfig::new(
                HybridWebhookVerifier::new(partner_verifying.clone()),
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

        emit_notice(&a, 88)?;
        a_worker.drain_due()?;
        let notice = sent_rx.try_recv()?;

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
        assert_eq!(
            worth_query_ops::OpsHome::new(&a.home)
                .effect(notice.effect)?
                .disposition(),
            EffectDisposition::ProbeExhausted
        );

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
        let inbox_key = replies.receive(&reply.headers, &reply.body)?.key;
        let home_id = a.home.home_id();
        let clock = a.clock.clone();
        let disk = a.disk;
        let people = a.people;
        drop((a_worker, replies, notices, a.ingress, a.home));

        // Reopen with a crash injected at `sync_cut` during admission drain.
        let plan = FaultPlan::crash_at(MediaOp::Sync, sync_cut, FaultEffect::CrashBefore);
        let media = worth_query_open::RamMedia::with_faults(&disk, plan);
        if let Ok((home, _)) =
            worth_query_open::HomeBuilder::<crate::suite::webhook_world::Shop>::new(
                media,
                crate::suite::webhook_world::config(home_id, &clock),
            )
            .open()
            && let Ok(ingress) = worth_jobs::WorthWebhookIngress::open(home.clone())
            && let Ok(replies) = ingress.mount::<Partner, _>(
                WebhookConfig::new(
                    HybridWebhookVerifier::new(partner_verifying.clone()),
                    people.partner,
                ),
                WebhookAdmission::new(|_, _| Ok(())),
            )
            && let Ok(mut worker) = replies
                .serve(worth_query_ops::HomeWorkerBuilder::new(&home))
                .build()
        {
            drop(worker.drain_due());
            drop((worker, replies, ingress, home));
        }
        disk.crash();

        // Reopen cleanly: when the crash landed after reply admission and
        // before outbound confirmation, on_reconcile must replay confirmation.
        let (home, _) = worth_query_open::HomeBuilder::<crate::suite::webhook_world::Shop>::new(
            worth_query_open::RamMedia::new(&disk),
            crate::suite::webhook_world::config(home_id, &clock),
        )
        .open()?;
        let ingress = worth_jobs::WorthWebhookIngress::open(home.clone())?;
        let replies = ingress.mount::<Partner, _>(
            WebhookConfig::new(
                HybridWebhookVerifier::new(partner_verifying),
                people.partner,
            ),
            WebhookAdmission::new(|_, _| Ok(())),
        )?;
        let inbox_admitted = matches!(
            replies.status(inbox_key)?,
            worth_jobs::InboxStatus::Admitted { .. }
        );
        let outbound_still_parked = worth_query_ops::OpsHome::new(&home)
            .effect(notice.effect)?
            .state()
            == EffectState::Uncertain;
        if inbox_admitted && outbound_still_parked {
            hit_stranded_window = true;
            let mut worker = replies
                .serve(worth_query_ops::HomeWorkerBuilder::new(&home))
                .build()?;
            for _ in 0..8 {
                worker.drain_due()?;
                if worth_query_ops::OpsHome::new(&home)
                    .effect(notice.effect)?
                    .state()
                    == EffectState::Completed
                {
                    break;
                }
                clock.advance(Duration::from_secs(5))?;
            }
            assert_eq!(
                worth_query_ops::OpsHome::new(&home)
                    .effect(notice.effect)?
                    .state(),
                EffectState::Completed,
                "on_reconcile must replay durable reply confirmation on ProbeExhausted effect"
            );
            home.close()?;
            assert!(
                replies.admit(inbox_key).is_err(),
                "confirmation failure must propagate, not drop"
            );
            break;
        }
    }
    assert!(
        hit_stranded_window,
        "crash sweep must hit the window between reply admission and outbound confirmation"
    );
    Ok(())
}

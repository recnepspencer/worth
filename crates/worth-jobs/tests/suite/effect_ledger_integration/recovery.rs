//! A crash between a reply's admission and its outbound confirmation is
//! recovered from what the admission recorded.
use std::time::Duration;

use worth_jobs::{
    Error, HybridWebhookVerifier, OutboundSigner, OutboundWebhooks, WebhookAdmission,
    WebhookConfig, WorthWebhookIngress,
};
use worth_query_host::HomeId;
use worth_query_open::RamMedia;
use worth_query_ops::EffectState;
use worth_query_ops::{DriverOutcome, EffectDisposition};
use worth_store::{FaultEffect, FaultPlan, MediaOp};

use super::{emit_ack, emit_notice, signing_key};
use crate::suite::webhook_world::{config, Partner, PartnerAck, ShipmentNotice, Shop, Test, World};

#[test]
fn reply_reconcile_recovers_confirmation_when_reopened_with_smaller_body_budget() -> Test {
    let mut hit_stranded_window = false;
    for sync_cut in 1u64..=8 {
        let (a, b) = (World::new()?, World::at(HomeId::from_bytes([62; 16]))?);
        let (key_a, key_b) = (signing_key(&a, "bud-a")?, signing_key(&b, "bud-b")?);
        let partner_verifying = key_b.verifying_key().clone();
        let notices = OutboundWebhooks::new(&a.ingress, OutboundSigner::new(key_a));
        let replies = a.ingress.mount::<Partner, _>(
            WebhookConfig::new(
                HybridWebhookVerifier::new(partner_verifying.clone()),
                a.people.partner,
            ),
            WebhookAdmission::new(|_, _| Ok(())),
        )?;
        let (tx, rx) = std::sync::mpsc::channel();
        let worker = notices.serve::<ShipmentNotice>(
            worth_query_ops::HomeWorkerBuilder::new(&a.home),
            move |signed| {
                tx.send(signed).map_err(|_| Error::InvalidConfig)?;
                Ok(DriverOutcome::Uncertain)
            },
        );
        let mut a_worker = replies.serve(worker).build()?;
        emit_notice(&a, 808)?;
        a_worker.drain_due()?;
        let notice = rx.try_recv()?;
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

        let plan = FaultPlan::crash_at(MediaOp::Sync, sync_cut, FaultEffect::CrashBefore);
        let media = RamMedia::with_faults(&disk, plan);
        if let Ok((home, _)) =
            worth_query_open::HomeBuilder::<Shop>::new(media, config(home_id, &clock)).open()
            && let Ok(ingress) = WorthWebhookIngress::open(home.clone())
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

        // Reopen cleanly with a smaller body budget than the admitted reply
        // body: recovery must use persisted correlation rather than re-decoding.
        let (home, _) = worth_query_open::HomeBuilder::<Shop>::new(
            RamMedia::new(&disk),
            config(home_id, &clock),
        )
        .open()?;
        let ingress = WorthWebhookIngress::open(home.clone())?;
        let mut tighter = WebhookConfig::new(
            HybridWebhookVerifier::new(partner_verifying),
            people.partner,
        );
        tighter.max_body_bytes = 8;
        let replies = ingress.mount::<Partner, _>(tighter, WebhookAdmission::new(|_, _| Ok(())))?;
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
                worth_query_ops::OpsHome::new(&home).effect(notice.effect)?.state(),
                EffectState::Completed,
                "reconcile must confirm parked effect from persisted correlation even under a smaller body budget"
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

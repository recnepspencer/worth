//! What lands in an admission commit is decided inside it: each race
//! below commits from within the admission's own attempt, single-threaded
//! and without sleeping, so the attempt runs again on what the race left
//! and lands exactly what that state allows.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use http::HeaderMap;
use worth_jobs::{
    Error, HmacVerifier, InboxKey, InboxStatus, RejectReason, WebhookAdmission, WebhookConfig,
    WebhookMount,
};
use worth_query_host::{Draft, GrantTarget};

use super::webhook_world::{
    paid, record, signed, Billing, InvoicePaid, RecordPayment, Shop, Test, World, SCOPE, SECRET,
};

type Mount = WebhookMount<Shop, Billing, HmacVerifier>;
type Race = dyn Fn(&Mount) -> Result<(), Error> + Send + Sync;

/// A billing mount whose admission runs `race` once, from inside the
/// first attempt of the first admission it drafts, before recording.
fn racing(w: &World, race: Box<Race>) -> Test<(Mount, Arc<AtomicBool>)> {
    let cell: Arc<OnceLock<Mount>> = Arc::new(OnceLock::new());
    let raced = Arc::new(AtomicBool::new(false));
    let (inner, flag) = (Arc::clone(&cell), Arc::clone(&raced));
    let admit = move |d: &mut Draft<'_, Shop, RecordPayment>, event: &InvoicePaid| {
        if !flag.swap(true, Ordering::SeqCst) {
            race(inner.get().ok_or(Error::InvalidConfig)?)?;
        }
        record(d, event)
    };
    let mut config = WebhookConfig::new(w.hmac(SECRET, None)?, w.people.billing);
    config.admission_targets = vec![GrantTarget::Scope(SCOPE)];
    let mount: Mount = w.ingress.mount(config, WebhookAdmission::new(admit))?;
    cell.set(mount.clone()).map_err(|_| "set once")?;
    Ok((mount, raced))
}

fn delivery(w: &World, invoice: u64, seq: u64) -> Test<(HeaderMap, Vec<u8>)> {
    let body = paid(invoice, seq)?;
    Ok((
        signed(SECRET, &format!("i{invoice}s{seq}"), w.seconds()?, &body)?,
        body,
    ))
}

fn receive(mount: &Mount, (headers, body): &(HeaderMap, Vec<u8>)) -> Result<InboxKey, Error> {
    Ok(mount.receive(headers, body)?.key)
}

#[test]
fn deactivating_the_integration_principal_mid_admission_rejects_it_and_lands_nothing() -> Test {
    let w = World::new()?;
    let home = w.home.clone();
    let billing = w.people.billing;
    let (mount, raced) = racing(
        &w,
        Box::new(move |_| Ok(home.governance().deactivate_principal(billing)?)),
    )?;
    let key = receive(&mount, &delivery(&w, 1, 1)?)?;
    let status = mount.admit(key)?;
    assert!(raced.load(Ordering::SeqCst));
    let rejected = InboxStatus::Rejected {
        reason: RejectReason::Authority,
    };
    assert_eq!((status, mount.status(key)?), (rejected, rejected));
    assert_eq!(w.payments()?, []);
    Ok(())
}

#[test]
fn a_higher_sequence_landing_mid_admission_supersedes_the_lower_one() -> Test {
    let w = World::new()?;
    let newer = delivery(&w, 1, 6)?;
    let (mount, raced) = racing(
        &w,
        Box::new(move |mount| {
            let key = receive(mount, &newer)?;
            let admitted = matches!(mount.admit(key)?, InboxStatus::Admitted { .. });
            admitted.then_some(()).ok_or(Error::InvalidConfig)
        }),
    )?;
    let key = receive(&mount, &delivery(&w, 1, 5)?)?;
    let status = mount.admit(key)?;
    assert!(raced.load(Ordering::SeqCst));
    assert_eq!(status, InboxStatus::Superseded { seen_seq: 6 });
    assert_eq!(w.payments()?, [(1, 6)], "sequence 5 never clobbered 6");
    Ok(())
}

#[test]
fn the_same_delivery_replayed_and_admitted_mid_admission_lands_once() -> Test {
    let w = World::new()?;
    let same = delivery(&w, 1, 1)?;
    let replay = same.clone();
    let (mount, raced) = racing(
        &w,
        Box::new(move |mount| {
            let again = mount.receive(&replay.0, &replay.1)?;
            match (again.status, mount.admit(again.key)?) {
                (InboxStatus::Deduplicated, InboxStatus::Admitted { .. }) => Ok(()),
                _ => Err(Error::InvalidConfig),
            }
        }),
    )?;
    let key = receive(&mount, &same)?;
    let status = mount.admit(key)?;
    assert!(raced.load(Ordering::SeqCst));
    assert!(matches!(status, InboxStatus::Admitted { .. }));
    assert_eq!(status, mount.status(key)?);
    assert_eq!(w.payments()?, [(1, 1)], "one landing, however many raced");
    Ok(())
}

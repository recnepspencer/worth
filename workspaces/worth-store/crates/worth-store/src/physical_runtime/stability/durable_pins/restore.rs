//! Replay the pin journal into a fresh kernel-backed table.
use std::collections::{BTreeMap, BTreeSet};

use worth_store_physical_format::DurablePhysicalRootManifest;

use super::event::{RootPinEvent, MAXIMUM_PIN_ENTRY_BYTES};
use crate::physical_runtime::stability::{inline_tail_of, PinnedPhysicalRoot};
use crate::physical_runtime::OrderedJournal;
use crate::pin_table::{RootPinCore, RootPinId, RootPinState};

/// The journal is damaged or unreadable; the caller keeps every root protected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime) struct RootPinJournalDamaged;

/// Replay entries `1..=head` in order through the same kernel transitions
/// that recorded them. Reader loans are process-local and start at zero.
/// Every pin still live must find its exact root among `prior_roots` and
/// `current`; one that cannot is damage, never a pin without its manifest.
///
/// Read one fixed window at a time and apply it oldest first.
pub(in crate::physical_runtime) fn replay(
    journal: &OrderedJournal<'_>,
    prior_roots: Vec<DurablePhysicalRootManifest>,
    current: DurablePhysicalRootManifest,
) -> Result<RootPinCore<PinnedPhysicalRoot>, RootPinJournalDamaged> {
    let roots: BTreeMap<u64, DurablePhysicalRootManifest> = prior_roots
        .into_iter()
        .chain(std::iter::once(current))
        .map(|root| (root.generation(), root))
        .collect();
    let head = journal
        .head()
        .map_err(|_| RootPinJournalDamaged)?
        .map_or(0, |entry| entry.position());
    let mut core = RootPinCore::default();
    let mut missing = BTreeSet::new();
    const WINDOW: usize = 32;
    let mut scratch = [0; MAXIMUM_PIN_ENTRY_BYTES as usize];
    let mut events = [const { None }; WINDOW];
    let mut routing_scratch = Vec::new();
    for first in (1..=head).step_by(WINDOW) {
        let last = first.saturating_add(WINDOW as u64 - 1).min(head);
        let mut count = 0;
        journal
            .visit_payload_window(
                first..=last,
                &mut scratch,
                &mut routing_scratch,
                |record, bytes| {
                    use crate::physical_runtime::OrderedJournalReadFailure;
                    let event =
                        RootPinEvent::decode(bytes).ok_or(OrderedJournalReadFailure::Damaged)?;
                    let birth =
                        u64::from_be_bytes(record.allocation_epoch()[..8].try_into().unwrap());
                    events[count] = Some((birth, event));
                    count += 1;
                    Ok(())
                },
            )
            .map_err(|_| RootPinJournalDamaged)?;
        for event in events[..count].iter_mut().rev() {
            let (birth, event) = event.take().expect("the window was read");
            apply(&mut core, &roots, &mut missing, birth, event)?;
        }
    }
    if missing
        .into_iter()
        .any(|pin| core.state(pin) != Some(RootPinState::Expired))
    {
        return Err(RootPinJournalDamaged);
    }
    Ok(core)
}

fn apply(
    core: &mut RootPinCore<PinnedPhysicalRoot>,
    roots: &BTreeMap<u64, DurablePhysicalRootManifest>,
    missing: &mut BTreeSet<RootPinId>,
    birth: u64,
    event: RootPinEvent,
) -> Result<(), RootPinJournalDamaged> {
    match event {
        RootPinEvent::Acquire {
            pin,
            root,
            policy,
            parent,
            inline_tail,
            payload,
        } => {
            let manifest = roots.get(&root).cloned();
            if manifest.is_none() {
                missing.insert(pin);
            }
            core.acquire_exact(
                pin,
                root,
                parent,
                policy,
                PinnedPhysicalRoot::of(manifest, inline_tail, payload),
            )
            .map_err(|_| RootPinJournalDamaged)?;
        }
        RootPinEvent::AcquireSuccessor {
            pin,
            policy,
            payload,
        } => {
            if birth == 0 {
                return Err(RootPinJournalDamaged);
            }
            let manifest = roots.get(&birth);
            if manifest.is_none() {
                missing.insert(pin);
            }
            core.acquire_exact(
                pin,
                birth,
                None,
                policy,
                PinnedPhysicalRoot::of(
                    manifest.cloned(),
                    manifest.and_then(inline_tail_of),
                    payload,
                ),
            )
            .map_err(|_| RootPinJournalDamaged)?;
        }
        RootPinEvent::Expiring { pin } => match core.state(pin).ok_or(RootPinJournalDamaged)? {
            RootPinState::Active => {
                core.expire(pin).map_err(|_| RootPinJournalDamaged)?;
            }
            RootPinState::Expiring => {}
            RootPinState::Expired => return Err(RootPinJournalDamaged),
        },
        RootPinEvent::Expired { pin } => complete(core, pin)?,
    }
    Ok(())
}

/// Drive a recorded `Expired` pin to `Expired`; it was drained when recorded.
fn complete(
    core: &mut RootPinCore<PinnedPhysicalRoot>,
    pin: RootPinId,
) -> Result<(), RootPinJournalDamaged> {
    for _ in 0..2 {
        match core.state(pin).ok_or(RootPinJournalDamaged)? {
            RootPinState::Expired => return Ok(()),
            RootPinState::Active | RootPinState::Expiring => {
                core.expire(pin).map_err(|_| RootPinJournalDamaged)?;
            }
        }
    }
    match core.state(pin) {
        Some(RootPinState::Expired) => Ok(()),
        _ => Err(RootPinJournalDamaged),
    }
}

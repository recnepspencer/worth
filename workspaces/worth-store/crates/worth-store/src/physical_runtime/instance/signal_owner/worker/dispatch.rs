//! The Signal owner thread's dispatch loop: abandonments, route commands and
//! posted settlement notifications, applied to the one graph in turn.
#[cfg(feature = "certification-test-authority")]
use std::sync::Mutex;
use std::sync::{atomic::Ordering, Arc};

use crate::physical_runtime::work::PhysicalWorkAbandonmentInbox;

use super::super::{
    graph::{PhysicalSignalAbandonmentFailure, PhysicalSignalGraph},
    mailbox::PhysicalSignalMailbox,
    route::PhysicalSignalRouteCommand,
    settlement_post::apply_posted_settlements,
};
use super::{PhysicalSignalWorkerLivenessGuard, PhysicalSignalWorkerShared};

pub(super) fn run_graph_worker(
    graph: &mut PhysicalSignalGraph,
    liveness: &PhysicalSignalWorkerLivenessGuard,
    shared: &PhysicalSignalWorkerShared,
) {
    let mut next_route = 0;
    let mut prefer_abandonment = true;
    loop {
        if shared.stopping.load(Ordering::Acquire) {
            break;
        }
        if prefer_abandonment {
            match apply_next_abandonment(graph, &liveness.abandonments, shared) {
                Ok(true) => {
                    prefer_abandonment = false;
                    continue;
                }
                Ok(false) => {}
                Err(_) => break,
            }
        }
        if let Some((route_slot, command)) = next_command(&liveness.mailboxes, next_route) {
            next_route = route_slot.saturating_add(1);
            // Settlements posted before this command was enqueued are on the
            // lane now; the command must observe them applied.
            apply_posted_settlements(graph, &liveness.settlements);
            #[cfg(feature = "certification-test-authority")]
            pause_after_dequeue_for_certification(shared);
            if !graph.apply_command(route_slot, command) {
                break;
            }
            publish_clock(graph, shared);
            prefer_abandonment = true;
            continue;
        }
        match apply_next_abandonment(graph, &liveness.abandonments, shared) {
            Ok(true) => {
                prefer_abandonment = false;
                continue;
            }
            Ok(false) => {}
            Err(_) => break,
        }
        if apply_posted_settlements(graph, &liveness.settlements) {
            publish_clock(graph, shared);
            continue;
        }
        shared.wake.wait(&shared.stopping);
    }
}

#[cfg(feature = "certification-test-authority")]
fn pause_at_gate(slot: &Mutex<Option<super::super::CertificationPhysicalSignalPauseGate>>) {
    let gate = slot
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_ref()
        .map(super::super::CertificationPhysicalSignalPauseGate::worker_handle);
    if let Some(gate) = gate {
        gate.arrive_and_wait();
    }
}

#[cfg(feature = "certification-test-authority")]
fn pause_after_dequeue_for_certification(shared: &PhysicalSignalWorkerShared) {
    pause_at_gate(&shared.pause_after_dequeue);
}

fn publish_clock(graph: &PhysicalSignalGraph, shared: &PhysicalSignalWorkerShared) {
    *shared
        .clock
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = graph.clock_basis();
}

fn apply_next_abandonment(
    graph: &mut PhysicalSignalGraph,
    abandonments: &PhysicalWorkAbandonmentInbox,
    _shared: &PhysicalSignalWorkerShared,
) -> Result<bool, PhysicalSignalAbandonmentFailure> {
    let Some(abandonment) = abandonments.pop() else {
        return Ok(false);
    };
    #[cfg(feature = "certification-test-authority")]
    pause_after_dequeue_for_certification(_shared);
    #[cfg(feature = "certification-test-authority")]
    pause_at_gate(&_shared.pause_abandonment_after_dequeue);
    #[cfg(feature = "certification-test-authority")]
    if _shared.fail_next_abandonment.swap(false, Ordering::AcqRel) {
        return Err(PhysicalSignalAbandonmentFailure::InjectedWorkerFailure);
    }
    graph.abandon_work(
        abandonment.identity(),
        abandonment.route(),
        abandonment.consumer(),
    )?;
    abandonment.complete();
    Ok(true)
}

fn next_command(
    mailboxes: &[Arc<PhysicalSignalMailbox>],
    next_route: usize,
) -> Option<(usize, PhysicalSignalRouteCommand)> {
    if mailboxes.is_empty() {
        return None;
    }
    for offset in 0..mailboxes.len() {
        let slot = next_route.wrapping_add(offset) % mailboxes.len();
        if let Some(command) = mailboxes[slot].pop() {
            return Some((slot, command));
        }
    }
    None
}

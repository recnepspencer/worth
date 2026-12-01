//! Return source selection and planning owners before terminal progression.
use crate::entry::{PhysicalRecoveryOpenRequest, PhysicalRecoveryOutcome};
use crate::progression::{
    AdmittedPhysicalRecovery, NamespaceDurablePhysicalRecovery, PlannedPhysicalRecovery,
    SelectedPhysicalRecovery, StagedPhysicalRecovery,
};

/// Runs recovery passes until one leaves no WAL-first root step deferred.
///
/// A pass publishes one root step; later steps of a WAL-first chain were
/// planned over the root it publishes. Handing off such a pass would admit
/// serving over a root that omits acknowledged WAL groups, and its first
/// checkpoint would retire them. Each later pass qualifies the same root
/// again and replays the next step, so only the converged pass hands off.
#[inline(never)]
pub(crate) fn recover(
    request: PhysicalRecoveryOpenRequest,
    yieldpoint: Option<worth_store::physical_runtime::PhysicalRecoveryProcessYieldpoint>,
) -> PhysicalRecoveryOutcome {
    let continuation = request.authority.continuation();
    let mut prior_effects = 0_u64;
    let mut outcome = recover_pass(request, yieldpoint.clone());
    loop {
        let deferred = match &outcome {
            PhysicalRecoveryOutcome::Recovered(handoff) => {
                handoff.publication_expectation().deferred_root_steps()
            }
            _ => return outcome.with_prior_recovery_effects(prior_effects),
        };
        if deferred == 0 {
            return outcome.with_prior_recovery_effects(prior_effects);
        }
        if let PhysicalRecoveryOutcome::Recovered(handoff) = &outcome {
            prior_effects = prior_effects.saturating_add(handoff.core().recovery_effect_count());
        }
        drop(outcome);
        let request = match continuation.request() {
            Ok(request) => request,
            Err(error) => return continuation_refused(Denial::Admission(error), prior_effects),
        };
        outcome = recover_pass(request, yieldpoint.clone());
        if let PhysicalRecoveryOutcome::Recovered(handoff) = &outcome {
            let left = handoff.publication_expectation().deferred_root_steps();
            if left >= deferred {
                let effects = prior_effects.saturating_add(handoff.core().recovery_effect_count());
                let stalled = Denial::Stalled {
                    deferred_root_steps: left,
                };
                return continuation_refused(stalled, effects);
            }
        }
    }
}

type Denial = crate::entry::PhysicalRecoveryRootStepContinuationDenial;

fn continuation_refused(denial: Denial, recovery_effects: u64) -> PhysicalRecoveryOutcome {
    PhysicalRecoveryOutcome::Refused(Box::new(crate::entry::PhysicalRecoveryRefusal::new(
        crate::entry::PhysicalRecoveryRefusalKind::RootStepContinuation(denial),
        recovery_effects,
    )))
}

#[inline(never)]
fn recover_pass(
    request: PhysicalRecoveryOpenRequest,
    yieldpoint: Option<worth_store::physical_runtime::PhysicalRecoveryProcessYieldpoint>,
) -> PhysicalRecoveryOutcome {
    let selected = match select_source(request, yieldpoint) {
        Ok(selected) => selected,
        Err(outcome) => return outcome,
    };
    recover_selected(selected)
}

#[inline(never)]
fn recover_selected(selected: SelectedPhysicalRecovery) -> PhysicalRecoveryOutcome {
    let planned = match selected.plan() {
        Ok(planned) => planned,
        Err(outcome) => return outcome,
    };
    recover_planned(planned)
}

#[inline(never)]
fn recover_planned(planned: PlannedPhysicalRecovery) -> PhysicalRecoveryOutcome {
    match planned.stage() {
        Ok(staged) => recover_staged(staged),
        Err(outcome) => outcome,
    }
}

#[inline(never)]
fn recover_staged(staged: StagedPhysicalRecovery) -> PhysicalRecoveryOutcome {
    match staged.publish() {
        Ok(published) => recover_published(published),
        Err(outcome) => outcome,
    }
}

#[inline(never)]
fn recover_published(published: NamespaceDurablePhysicalRecovery) -> PhysicalRecoveryOutcome {
    match published.reopen() {
        Ok(reopened) => reopened.finish(),
        Err(outcome) => outcome,
    }
}

#[inline(never)]
fn select_source(
    request: PhysicalRecoveryOpenRequest,
    yieldpoint: Option<worth_store::physical_runtime::PhysicalRecoveryProcessYieldpoint>,
) -> Result<SelectedPhysicalRecovery, PhysicalRecoveryOutcome> {
    let admitted = match match yieldpoint {
        Some(yieldpoint) => request.admit_with_process_yieldpoint(yieldpoint),
        None => request.admit(),
    } {
        Ok(admitted) => admitted,
        Err(refusal) => return Err(PhysicalRecoveryOutcome::Refused(Box::new(refusal))),
    };
    discover_source(admitted)
}

#[inline(never)]
fn discover_source(
    admitted: AdmittedPhysicalRecovery,
) -> Result<SelectedPhysicalRecovery, PhysicalRecoveryOutcome> {
    let discovered = admitted.discover()?;
    discovered.select()
}

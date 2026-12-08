use worth_proof::TransitionOutcome;
use worth_store::physical_runtime::{
    PhysicalMutationOutcome, PhysicalMutationPreparationOutcome, PhysicalMutationPreparationSuccess,
};

#[expect(
    dead_code,
    reason = "Compile-only positive consumer witness; its signature and body are checked without fabricating admitted runtime inputs."
)]
fn consume_preparation(outcome: PhysicalMutationPreparationOutcome) {
    match outcome.into_raw() {
        TransitionOutcome::Success(PhysicalMutationPreparationSuccess::Prepared(prepared)) => {
            let handle = prepared.start();
            consume_terminal(handle.wait());
        }
        TransitionOutcome::Success(PhysicalMutationPreparationSuccess::Completed(completed)) => {
            let acknowledgment = completed.into_acknowledgment();
            let _ = acknowledgment.performance_evidence();
        }
        TransitionOutcome::Success(PhysicalMutationPreparationSuccess::ProvenNoEffect(fate)) => {
            let _ = fate.mutation_identity();
        }
        TransitionOutcome::Success(PhysicalMutationPreparationSuccess::Indeterminate(fate)) => {
            let _ = fate.mutation_identity();
        }
        TransitionOutcome::Denied(denial) => {
            let _ = denial;
        }
        TransitionOutcome::Deferred(deferred) => {
            let _ = deferred;
        }
        TransitionOutcome::Stale(stale) => {
            let _ = stale;
        }
        TransitionOutcome::RebindRequired(rebind) => {
            let _ = rebind;
        }
        TransitionOutcome::Failed(failure) => {
            let _ = failure;
        }
    }
}

#[expect(
    dead_code,
    reason = "Compile-only positive consumer witness; its signature and body are checked without fabricating admitted runtime inputs."
)]
fn consume_terminal(outcome: PhysicalMutationOutcome) {
    match outcome {
        PhysicalMutationOutcome::Completed(completed) => {
            let _ = completed.into_acknowledgment();
        }
        PhysicalMutationOutcome::ProvenNoEffect(fate) => {
            let _ = fate.mutation_identity();
        }
        PhysicalMutationOutcome::Indeterminate(fate) => {
            let _ = fate.mutation_identity();
        }
    }
}

pub(crate) fn main() {}

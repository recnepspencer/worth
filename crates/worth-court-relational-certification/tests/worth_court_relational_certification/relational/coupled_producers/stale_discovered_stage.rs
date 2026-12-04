//! A competing Native publication between discovery and final validation wins.
use super::*;
use worth_relational::facade::transactions::{ConflictClass, TransactionCommitError};
use worth_testkit_relational::durable_medium::TestDurableMedium;

struct CompetingWriter<'a>(&'a World);

impl RelationalAuthoredCoupledProducerAssembly for CompetingWriter<'_> {
    fn discovers_authored_stages(&self) -> bool {
        true
    }

    fn assemble(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        candidate: &mut RelationalAuthoredCoupledCandidate<'_>,
    ) -> Result<ControlFlow<()>, RelationalCoupledAssemblyFailure> {
        let world = self.0;
        let pin = candidate.pin_source(execution)?;
        candidate.admit_next_authored_stage(&world.runtime, execution, world.carrier)?;
        candidate.append_authored_stage(
            execution,
            world.carrier,
            &RelationalContentAttachments::default(),
            vec![update(world.carrier, "discovered-refresh")],
        )?;
        assert!(candidate
            .pin_source(execution)?
            .candidate_identity()
            .includes_assembly_prefix(pin.candidate_identity()));

        // Advance the same Native head after discovery and before the sealed
        // proposal is compared with its original basis.
        let mut competing = begin_main_transaction(&world.runtime);
        competing
            .push_batch(
                update(world.carrier, "competing-edit"),
                execution.allocation_policy(),
            )
            .unwrap();
        let winner = competing.commit(execution, &world.runtime).unwrap();
        release_test_commit_snapshot(&world.runtime, &winner);
        Ok(ControlFlow::Continue(()))
    }
}

#[test]
fn discovered_stages_refuse_after_an_intervening_head_commit() {
    let host = request();
    let execution = &ExecutionRequest::serial(&host);
    let world = World::new(execution, true, true);
    refuse_intervening_commit(execution, &world);
}

#[test]
fn discovered_stages_refuse_without_leaving_a_durable_artifact() {
    let host = request();
    let execution = &ExecutionRequest::serial(&host);
    let medium = TestDurableMedium::new();
    let world = World::with_durable_medium(execution, medium.attachment());
    let initial = medium.committed_artifacts().unwrap().len();
    refuse_intervening_commit(execution, &world);
    assert_eq!(medium.committed_artifacts().unwrap().len(), initial + 1);
}

fn refuse_intervening_commit(execution: &ExecutionRequest<'_, '_>, world: &World) {
    let before = world.runtime.history().immutable_commit_count();
    let source = cold::facts(&world.runtime, execution, &[world.source]);
    let outcome = world.prepare_stages(execution, &[], &CompetingWriter(world));
    assert!(
        matches!(
            outcome,
            Err(TransactionCommitError::Conflict { ref error, .. })
                if matches!(error.class, ConflictClass::StaleValidationBasis { .. })
        ),
        "{outcome:?}"
    );
    assert_eq!(world.runtime.history().immutable_commit_count(), before + 1);
    let after = cold::facts(&world.runtime, execution, &[world.source]);
    assert_eq!(
        source[0].authoritative_aspect_state,
        after[0].authoritative_aspect_state
    );
}

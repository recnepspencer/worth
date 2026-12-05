//! The live holder may retry or close after the rollback has reached the durable fold.
use super::*;
use std::num::NonZeroU64;
use worth_foundational::facade::{DurableWorldOwnerIdentity, HomeIdentity, WorldOwnerSlotIdentity};
use worth_foundational_identities::facade::CanonicalDigestId;

#[test]
fn acknowledged_initial_accepts_only_the_live_owners_interrupted_rollback() {
    use QueryOriginalOperationPosition::{Initial, Resolving};
    let home = HomeIdentity::from_observed_bytes([13; 16]).unwrap();
    let owner =
        DurableWorldOwnerIdentity::from_recorded(home, WorldOwnerSlotIdentity::from_recorded(1));
    let branch = DurableProductBranchIncarnation::from_recorded(owner, 2);
    let revision = CanonicalDigestId::new([3; 32]);
    let identity =
        ProgramSupportObligationIdentity::from_recorded(home, NonZeroU64::new(2).unwrap());
    let mut ledger = QueryObligationLedger::empty(home);
    let mut generations = QueryObligationPublicationGenerations::from_journal(&ledger);
    let installed = ledger
        .prepare(
            QueryProgramSupportRecord::Install { revision },
            &mut generations,
        )
        .unwrap();
    ledger.readmit(installed).unwrap();
    let retained = ledger
        .prepare_scoped(
            QueryOriginalOperationRecord::Retain(QueryOriginalOperationObligation {
                identity,
                data: QueryOriginalOperationData {
                    revision: *revision.bytes(),
                    program: "program".into(),
                    action: "edit".into(),
                    binding: "item".into(),
                    branch: "main".into(),
                    description: vec![0],
                },
                position: Initial,
            })
            .into(),
            Some(branch),
            &mut generations,
        )
        .unwrap();
    ledger.readmit(retained).unwrap();
    for position in [Resolving, Initial] {
        let frame = ledger
            .prepare(
                QueryOriginalOperationRecord::Advance { identity, position },
                &mut generations,
            )
            .unwrap();
        ledger.readmit(frame).unwrap();
    }
    let claimant = Arc::new(());
    let mut state = QueryObligationState {
        pending_output_discharges: Default::default(),
        retired_branches: Default::default(),
        demand_lifecycles: Default::default(),
        local_operations: Default::default(),
        original_execution_claims: BTreeMap::from([(identity, Arc::downgrade(&claimant))]),
        entries: BTreeMap::new(),
        journal: Some(QueryObligationJournalState::from_ledger(ledger)),
        cold_adoption_summary: Default::default(),
    };
    assert_eq!(
        state.admit_original_progress(identity, Some(Initial), Resolving, &claimant),
        Ok(Some(Initial))
    );
    assert_eq!(
        state.admit_original_progress(identity, None, Resolving, &claimant),
        Ok(Some(Initial))
    );
    assert_eq!(
        state.admit_original_progress(identity, None, Resolving, &Arc::new(())),
        Err(QueryObligationDenial::ObligationSubjectMismatch)
    );
}

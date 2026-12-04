//! Actual prepaid destinations and the public normalized-checkpoint path.
use super::*;
#[test]
fn every_owner_envelope_fills_its_original_prepaid_occurrence_destination() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    for tag in [1, 2, 3] {
        let journey = Journey::new(&request, tag);
        assert_eq!(journey.occurrence, journey.expected);
        journey.fixture.finish(&request);
    }
}
#[test]
fn normalized_checkpoint_refuses_a_retired_world_row_dialect() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let journey = Journey::new(&request, 1);
    let checkpoint = journey.checkpoint(&request);
    let mut selected = checkpoint.bytes().to_vec();
    assert_eq!(&selected[8..12], &4u32.to_le_bytes());
    assert_eq!(&selected[52..56], &11u32.to_le_bytes());
    selected[52..56].copy_from_slice(&10u32.to_le_bytes());
    rehash(&mut selected);
    let denial = journey.refusal(&request, Some(selected), |_| {});
    assert!(matches!(
        denial,
        WorldReadmissionDenial::Medium(WorldDurableMediumDenial::Frame(
            WorldDurableFrameDenial::UnsupportedVersion(_)
        ))
    ));
    drop(checkpoint);
    journey.fixture.finish(&request);
}

#[test]
fn selected_checkpoint_refuses_a_forged_mainline_depth() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let journey = Journey::new(&request, 1);
    let checkpoint = journey.checkpoint(&request);
    let mut selected = checkpoint.bytes().to_vec();
    // The last ordinary row ends with a depth, a jump to its parent, and
    // absent provenance and merge points.
    let depth = selected.len() - (8 + 17 + 1 + 1);
    assert_eq!(&selected[depth..depth + 8], &1u64.to_le_bytes());
    assert_eq!(selected[depth + 8], 1);
    selected[depth] = 2;
    rehash(&mut selected);
    assert!(matches!(
        journey.refusal(&request, Some(selected), |_| {}),
        WorldReadmissionDenial::BranchLineage
    ));
    drop(checkpoint);
    journey.fixture.finish(&request);
}

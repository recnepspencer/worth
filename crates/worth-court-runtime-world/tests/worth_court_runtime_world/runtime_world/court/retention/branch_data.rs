//! Public DATA preparation only: these bytes grant no owner or Native authority.
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use worth_execution::{ExecutionImmutableBytes, ExecutionRequest, ExecutionRequestArrayBuilder};
use worth_foundational::facade::*;
use worth_relational::facade::durability::RelationalWorldSourceDescription;

use super::artifact_source::Fixture;
use super::durable_siblings::{create, root};
use worth_runtime_world::facade::*;

#[derive(Debug)]
struct ObservedDataCut {
    source: Box<dyn WorldCheckpointReadSource>,
    reads: Arc<AtomicUsize>,
    covered: [u64; 3],
}
impl WorldCheckpointReadSource for ObservedDataCut {
    fn read(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<WorldCheckpointReadView, WorldDurableMediumDenial> {
        self.source.read(request)
    }
    fn read_journal_record(
        &self,
        request: &ExecutionRequest<'_, '_>,
        journal: WorldDurableJournal,
        position: u64,
    ) -> Result<WorldCheckpointJournalRecord, WorldDurableMediumDenial> {
        let which = match journal {
            WorldDurableJournal::Branches => 0,
            WorldDurableJournal::Custody => 1,
            WorldDurableJournal::Occurrences => 2,
        };
        assert!(position > self.covered[which]);
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.source.read_journal_record(request, journal, position)
    }
    fn observe_selection(
        &self,
        _: &WorldCheckpointSubject,
    ) -> Result<Option<WorldCheckpointSelection>, WorldDurableMediumDenial> {
        unreachable!("DATA preparation never selects a checkpoint")
    }
}
fn bytes(request: &ExecutionRequest<'_, '_>, input: &[u8]) -> ExecutionImmutableBytes {
    let mut out = ExecutionRequestArrayBuilder::allocate(*request, input.len()).unwrap();
    out.extend_from_slice(input).unwrap();
    out.seal_immutable_bytes().unwrap()
}

#[test]
fn protected_home_data_prepares_every_branch_from_selected_image_and_original_tail() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let mut f = Fixture::journal(&request);
    let primary = root(&mut f, &request);
    let create_from_primary = |name| match create(&f, &request, &primary, name, true, false) {
        RuntimeWorldBranchCreationOutcome::Performed(branch) => branch,
        other => panic!("the original branch creation: {other:?}"),
    };
    let sibling = create_from_primary("sibling");
    let selected = f
        .world
        .checkpoint_port()
        .unwrap()
        .prepare_home_checkpoint(&request)
        .unwrap();
    let covered = f.recorder.heads();
    let image = bytes(&request, selected.bytes());
    drop(selected);
    let other = create_from_primary("other");
    let tail_count = f
        .recorder
        .heads()
        .into_iter()
        .zip(covered)
        .map(|(head, cut)| head - cut)
        .sum::<u64>();
    assert!(tail_count > 0);
    let reads = Arc::new(AtomicUsize::new(0));
    let source = Box::new(ObservedDataCut {
        source: f.recorder.data_snapshot(Some(image), |_| {}),
        covered,
        reads: reads.clone(),
    });
    let native = f.native.owner_component_services().basis_port();
    let expected = [&primary, &sibling, &other].map(|branch| {
        RelationalWorldSourceDescription::Recorded(
            native
                .export_recorded_retained_component(&request, branch.basis().relational_basis())
                .unwrap(),
        )
    });
    let prepared =
        PreparedWorldHomeData::from_home_source(f.recorder.binding().clone(), source, &request)
            .unwrap();
    let catalog = prepared.native_selection().unwrap();
    assert_eq!(catalog.heads().len(), 3);
    for source in &expected {
        assert!(catalog.heads().contains(source));
    }
    let selected = catalog.selected_checkpoint().unwrap();
    assert_eq!(selected.heads().len(), 2);
    assert!(selected.heads().contains(&expected[0]));
    assert!(selected.heads().contains(&expected[1]));
    assert!(!selected.heads().contains(&expected[2]));
    assert_eq!(reads.load(Ordering::Relaxed) as u64, tail_count);
    drop((primary, sibling, other));
    f.finish(&request);
}

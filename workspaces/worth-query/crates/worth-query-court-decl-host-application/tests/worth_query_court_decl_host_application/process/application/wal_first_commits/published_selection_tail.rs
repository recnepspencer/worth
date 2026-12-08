//! WAL-first commits stage no root-selection tail: the selectors and catalog
//! on media keep naming the last checkpointed root until a checkpoint
//! publishes the committed chain. That checkpoint writes only the published
//! root's tail, linked to the root retained below it (the durable root, when
//! the chain's intermediate roots stay unwritten), and a reopen selects it.
use std::path::Path;

use super::{append, open, payload, payload_of};
use crate::media_case::with_world_serving;
use worth_execution::ExecutionRequest;
use worth_store_application::StoreCommitDurability;
use worth_store_physical_format::{BootstrapCatalog, DurableRootSelector, RecordArtifactFile};

/// `(current root, its linked root, previous root, its linked root, catalog
/// root)` as decoded from the selection on media.
type Selection = (u64, u64, u64, u64, u64);

fn selection(location: &Path) -> Selection {
    let records = location.join("families").join("records");
    let decode = |artifact: RecordArtifactFile| {
        DurableRootSelector::decode(&std::fs::read(records.join(artifact.file_name())).unwrap())
            .unwrap()
    };
    let current = decode(RecordArtifactFile::CurrentRootSelector);
    let previous = decode(RecordArtifactFile::PreviousRootSelector);
    // Reciprocal links name each selector by its own root generation.
    assert_eq!(current.identity().get(), current.root_generation());
    assert_eq!(previous.identity().get(), previous.root_generation());
    assert_eq!(
        current.linked_selector().map(|id| id.get()),
        current.linked_root_generation()
    );
    assert_eq!(
        previous.linked_selector().map(|id| id.get()),
        previous.linked_root_generation()
    );
    let catalog = BootstrapCatalog::decode(
        &std::fs::read(records.join(RecordArtifactFile::BootstrapCatalog.file_name())).unwrap(),
    )
    .unwrap();
    (
        current.root_generation(),
        current.linked_root_generation().unwrap(),
        previous.root_generation(),
        previous.linked_root_generation().unwrap(),
        catalog.current_root().generation().get(),
    )
}

#[test]
fn checkpoint_selects_the_published_root_linked_to_the_retained_root() {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("published-selection-tail");
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let durability = StoreCommitDurability::StrictFullSync;
    let home = open(&location, durability, true, &execution);
    home.home.checkpoint(&execution).expect("Home checkpoint");
    let (durable, ..) = selection(&location);

    let (committed, last) = with_world_serving(&home, |serving| {
        let committed = (1..=4u8)
            .map(|step| {
                let record = append(serving, [step; 32], &payload(step, 96)).persisted_records()[0];
                // Each commit is WAL-first: the selection on media is untouched.
                assert_eq!(
                    selection(&location).0,
                    durable,
                    "commit {step} selected nothing"
                );
                (step, record)
            })
            .collect::<Vec<_>>();
        // Four committed roots collapse into one: the intermediate roots are
        // never written, so the published root links to the durable root.
        assert_eq!(serving.publish_committed_backlog(), Ok(true));
        let published = durable + 4;
        assert_eq!(
            selection(&location),
            (published, durable, durable, published, published)
        );
        // A single-commit chain links to its own source root.
        let last = append(serving, [5; 32], &payload(5, 96)).persisted_records()[0];
        assert_eq!(serving.publish_committed_backlog(), Ok(true));
        let next = published + 1;
        assert_eq!(
            selection(&location),
            (next, published, published, next, next)
        );
        (committed, last)
    });

    home.home.checkpoint(&execution).expect("Home checkpoint");
    crate::durable_run::world::close(home, &execution);
    let home = open(&location, durability, false, &execution);
    with_world_serving(&home, |serving| {
        for (step, record) in &committed {
            assert_eq!(payload_of(serving, *record), Some(payload(*step, 96)));
        }
        assert_eq!(payload_of(serving, last), Some(payload(5, 96)));
    });
    crate::durable_run::world::close(home, &execution);
}

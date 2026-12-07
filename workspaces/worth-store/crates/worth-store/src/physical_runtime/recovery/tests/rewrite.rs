use worth_proof::NonEmpty;

use super::fixture::{append_wal_group, mutation_request, prepared, record_frame, Selection};
use super::{read_record, Home, PhysicalOpenMode};
use crate::physical_runtime::{PhysicalMutationOutcome, PhysicalRecordId};

#[test]
fn inline_rewrite_replays_after_wal_only_and_unselected_candidate_crashes() {
    recover_rewrite(false);
}

#[test]
fn extent_rewrite_replays_after_wal_only_and_unselected_candidate_crashes() {
    recover_rewrite(true);
}

fn recover_rewrite(extent: bool) {
    let home = Home::new();
    let runtime = home.open(PhysicalOpenMode::CreateNew).unwrap().runtime;
    let bytes = vec![34; if extent { 64 * 1024 } else { 96 }];
    let append = home.prepare_batch(&runtime, 1, [bytes.clone()]);
    let PhysicalMutationOutcome::Completed(completed) = append.start().wait() else {
        panic!("source record must commit")
    };
    let record = completed.persisted_records()[0];
    assert!(runtime.publish_committed_backlog().unwrap());
    let published = Selection::capture(&home);
    let source = record_frame(&runtime, record);
    let submission = runtime.record_submission();
    let request = mutation_request(&runtime, 2);
    let rewrite = if extent {
        submission.rewrite_selected_extent_record(
            home.placement,
            request,
            PhysicalRecordId::from_persisted(record),
        )
    } else {
        submission.rewrite_selected_inline_segment(home.placement, request)
    };
    append_wal_group(&runtime, NonEmpty::new(prepared(rewrite), Vec::new()));
    drop(runtime);

    let first = home.open(PhysicalOpenMode::OpenExisting).unwrap();
    assert_eq!(first.report.replayed_wal_frames, 1);
    assert_eq!(read_record(&first.runtime, record), bytes);
    let destination = record_frame(&first.runtime, record);
    assert_ne!(source, destination);
    let generation = first.report.recovered_generation;
    drop(first);

    // Leave the first replay's actual candidate artifacts in place and
    // restore the durable selection point from before the rewrite.
    published.restore();
    let second = home.open(PhysicalOpenMode::OpenExisting).unwrap();
    assert_eq!(second.report.replayed_wal_frames, 1);
    assert_eq!(second.report.recovered_generation, generation);
    assert!(second.report.discarded_orphan_files > 0);
    assert_eq!(read_record(&second.runtime, record), bytes);
    assert_eq!(record_frame(&second.runtime, record), destination);
    drop(second);
    let clean = home.open(PhysicalOpenMode::OpenExisting).unwrap();
    assert_eq!(clean.report.replayed_wal_frames, 0);
    assert_eq!(read_record(&clean.runtime, record), bytes);
}

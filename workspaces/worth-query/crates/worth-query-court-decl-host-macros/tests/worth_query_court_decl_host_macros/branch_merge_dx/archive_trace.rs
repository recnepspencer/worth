//! S4 and S24: recorded refusal and settlement of offline archives.
use crate::semantic_git_trace::{answered, only, run, volatile, Held, Took};
use worth_query_host::facade::audit::BranchAuditOperation;
use worth_query_host::facade::branches::{MergeDenial, ReviewArchive};

use super::review_archive_court::{approve_imported, audited, import};
use super::review_archive_refusal_court::importer;
use super::*;

fn recorded(room: &Stockroom, reply: &'static str) -> Held {
    let mut held = Held::reply(reply);
    held.counter
        .insert("main", room.on_hand(room.main(), "bolt") - 100);
    held
}

#[test]
fn archive_trace_keeps_a_missing_frontier_and_a_damaged_packet_from_landing() {
    for directory in [false, true] {
        let medium = if directory { "directory" } else { "memory" };
        let (target, archive) = importer(directory, "archive-trace");
        let path = directory.then(|| home_path("archive-trace-foreign"));
        let unrelated = Stockroom::open(path, 0);
        trace_foreign(medium, &unrelated, &archive);
        trace_settlement(medium, &target, &archive);
    }
}

fn trace_foreign(medium: &str, unrelated: &Stockroom, archive: &ReviewArchive) {
    run(&format!("archive_foreign_{medium}"), 11, |trace| {
        let refused = import(unrelated, archive.bytes(), archive.digest())
            .err()
            .expect("the import refuses");
        let reply = match refused {
            BranchDenial::Merge(MergeDenial::ReviewArchiveFrontierMissing) => {
                "ReviewArchiveFrontierMissing"
            }
            other => panic!("no shared frontier: {other:?}"),
        };
        volatile(trace, only("ReceiveForeignArchive"));
        answered(trace, only("ImportArchive"), recorded(unrelated, reply));
    });
}

fn trace_settlement(medium: &str, target: &Stockroom, archive: &ReviewArchive) {
    run(&format!("archive_settlement_{medium}"), 13, |trace| {
        // The exporter and receiver share the baseline. The model retains
        // the packet's source in the same abstract commit table.
        answered(trace, only("CreateBranch"), Held::reply("Created"));
        answered(
            trace,
            Took::edit("eco", "receive", 5),
            Held::reply("Committed"),
        );
        volatile(trace, only("ExportArchive"));

        let mut tampered = archive.bytes().to_vec();
        let middle = tampered.len() / 2;
        tampered[middle] ^= 1;
        let refused = import(target, &tampered, archive.digest())
            .err()
            .expect("the import refuses");
        let reply = match refused {
            BranchDenial::ReviewArchive(cause)
                if format!("{:?}", cause.kind()) == "ArchiveChecksumMismatch" =>
            {
                "ArchiveRejected"
            }
            other => panic!("the archive checksum refuses: {other:?}"),
        };
        // The model alters the source from commit 1 to commit 0.
        volatile(trace, only("TamperArchive"));
        answered(trace, only("ImportArchive"), recorded(target, reply));

        approve_imported(target, archive);
        assert_eq!(
            audited(target, BranchAuditOperation::ImportReviewArchive).len(),
            2
        );
        volatile(trace, only("ExportArchive"));
        answered(trace, only("ImportArchive"), recorded(target, "Imported"));
    });
}

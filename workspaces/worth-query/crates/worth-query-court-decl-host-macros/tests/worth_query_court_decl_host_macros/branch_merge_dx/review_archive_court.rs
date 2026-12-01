//! A sealed review can export its actual retained source and is audited.
use worth_query_host::facade::audit::BranchAuditOperation;

use super::reviewing::{propose, proposed, retitle};
use super::*;

#[test]
fn a_live_review_exports_the_same_bytes_twice_and_records_each_export() {
    on_each_medium("archive-export", |room| {
        let main = room.main();
        room.edit(main, "bolt", retitle("shared bolt"));
        let side = room.cut(main, "offline");
        room.edit(side, "bolt", retitle("offline bolt"));
        let proposal = proposed(propose(&room, main, side, "archive"));
        let session = room.session();
        let branches = session.branches();
        let archive = branches.export_review_archive(proposal.id()).unwrap();
        assert_eq!(
            branches.export_review_archive(proposal.id()).unwrap(),
            archive
        );
        assert!(archive.starts_with(b"WQREVW01"));
        let audit = branches.audit_log(None, 256).unwrap();
        let exports = audit
            .iter()
            .filter(|entry| entry.operation() == Some(BranchAuditOperation::ExportReviewArchive))
            .collect::<Vec<_>>();
        assert_eq!(exports.len(), 2);
        for entry in exports {
            assert_eq!(entry.principal().1, "owner");
            assert_eq!(entry.refusal_code(), None);
        }
    });
}

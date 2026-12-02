//! A persistent name follows the selected workspace commit and survives redo.
use super::reconciliation::{birth, on_both, part};
use super::*;
use worth_query_host::facade::branches::BranchAuditOperation;

#[test]
fn workspace_navigation_reselects_persistent_names_and_audits_the_moves() {
    on_both("undo-names", |home, clock| {
        let session = home.session(authenticated(home, clock));
        let branch = session.branch();
        birth(&session, branch, "base", "base-origin");
        let base = part(&session, branch, "base").unwrap()[0].name;
        birth(&session, branch, "face", "face-origin");
        let face = part(&session, branch, "face").unwrap()[0].name;

        let steps = session.undo();
        let back = steps.undo(steps.cursor().unwrap().head).unwrap();
        assert!(part(&session, branch, "face").is_err());
        assert_eq!(part(&session, branch, "base").unwrap()[0].name, base);
        let forward = steps.redo(back.current_head).unwrap();
        assert_eq!(part(&session, branch, "face").unwrap()[0].name, face);

        let audit = session.branches().audit_log(None, 64).unwrap();
        for (operation, revision) in [
            (BranchAuditOperation::Undo, back.current_head.generation()),
            (
                BranchAuditOperation::Redo,
                forward.current_head.generation(),
            ),
        ] {
            assert!(audit.iter().any(|entry| {
                entry.operation() == Some(operation)
                    && entry.principal().1 == "owner"
                    && entry.revision() == Some(revision)
                    && entry.refusal_code().is_none()
            }));
        }
    });
}

//! Row 8 (disclosure): a principal who may not move the workspace learns
//! nothing of it: two Homes differing in commits, labels and redo tip refuse
//! alike, byte for byte, and every attempt is audited under its principal.
use worth_query_host::facade::branches::BranchAuditOperation;

use super::*;

/// What counsel, who may not govern branches, is told by each undo call.
fn transcript(desk: &Desk, token: UndoHeadToken) -> String {
    let counsel = desk.session_of("counsel");
    let undo = counsel.undo();
    format!(
        "{:?}|{:?}|{:?}|{:?}",
        undo.cursor(),
        undo.undo(token),
        undo.redo(token),
        undo.watch().map(|_| "watching")
    )
}

#[test]
fn an_unauthorized_principal_is_refused_alike_whatever_the_workspace_holds() {
    let plain = Desk::open(None);
    plain.labelled("Receive", "bolt", Edit::Receive(1));
    let busy = Desk::open(Some(home_path("disclosure")));
    for (label, amount) in [("Secret one", 3), ("Secret two", 5), ("Secret three", 7)] {
        busy.labelled(label, "nut", Edit::Receive(amount));
    }
    busy.undone();

    let plain_head = plain.cursor().head;
    let busy_head = busy.cursor().head;
    let refused = transcript(&plain, plain_head);
    assert_eq!(refused, transcript(&busy, busy_head));
    assert!(
        refused == "Err(Unauthorized)|Err(Unauthorized)|Err(Unauthorized)|Err(Unauthorized)",
        "{refused}"
    );
    assert_eq!(busy.cursor().head, busy_head, "nothing moved");

    let audit = busy
        .session()
        .branches()
        .audit_log(None, 64)
        .expect("the owner reads the audit");
    let counsel: Vec<_> = audit
        .iter()
        .filter(|entry| entry.principal().1 == "counsel")
        .map(|entry| {
            (
                entry.operation(),
                entry.revision(),
                entry.refusal_code().is_some(),
            )
        })
        .collect();
    assert_eq!(
        counsel,
        [
            (Some(BranchAuditOperation::Undo), None, true),
            (Some(BranchAuditOperation::Redo), None, true),
        ],
        "each refused move is audited under counsel"
    );
    let owner_undo = audit
        .iter()
        .find(|entry| {
            entry.operation() == Some(BranchAuditOperation::Undo) && entry.principal().1 == "owner"
        })
        .expect("the owner's undo is audited");
    assert_eq!(owner_undo.revision(), Some(busy_head.generation()));
    assert_eq!(owner_undo.refusal_code(), None);
}

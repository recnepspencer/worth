//! Owner mutations settle through the same Home boundary as session writes.
use std::num::NonZeroUsize;
use std::path::PathBuf;

use worth_query_decl::facade::application_schema::ApplicationOperationMarkerIdentity;
use worth_query_host::facade::diagnostics::{TransactionKind, TransactionTapConfig};
use worth_query_host::facade::storage::PinId;

use super::schema::project_access::{GrantScopeAccessOperation, RevokeScopeAccessOperation};
use super::*;

#[test]
fn scope_access_grant_emits_the_landed_head_and_releases_redo_custody() {
    on_each_medium("grant-settlement", |home| {
        assert_settlement(
            home,
            <GrantScopeAccessOperation as ApplicationOperationMarkerIdentity<BoardSchema>>::IDENTIFIER,
            || {
                grant(home);
            },
        );
    });
}

#[test]
fn scope_access_revoke_emits_the_landed_head_and_releases_redo_custody() {
    on_each_medium("revoke-settlement", |home| {
        let granted = grant(home);
        assert_settlement(
            home,
            <RevokeScopeAccessOperation as ApplicationOperationMarkerIdentity<BoardSchema>>::IDENTIFIER,
            || home.shared_access().revoke_scope_access(granted.id()).unwrap(),
        );
    });
}

fn grant(home: &BoardHome) -> worth_query_host::facade::shared_access::ScopeAccessGrant {
    home.shared_access()
        .grant_scope_access(PROJECT.to_owned(), identity(ALICE), ScopeAccess::ReadOnly)
        .unwrap()
}

fn assert_settlement(home: &BoardHome, operation: &str, mutate: impl FnOnce()) {
    let session = home.session(owner(home));
    rename(home, "Flight");
    let before_undo = pins(home);
    let cursor = session.undo().cursor().unwrap();
    let undone = session.undo().undo(cursor.head).unwrap();
    assert!(undone.cursor.can_redo);
    let after_undo = pins(home);
    assert_eq!(after_undo.len(), before_undo.len() + 1);

    let tap = home
        .diagnostics()
        .subscribe_transactions(TransactionTapConfig::bounded(4).unwrap(), || {})
        .unwrap();
    mutate();
    // Inspect physical custody before the cursor can reconcile it.
    let after_write = pins(home);
    let events = tap.drain_since(0).events;
    assert_eq!(
        (after_write, events.len()),
        (before_undo, 1),
        "pins and events immediately after {operation}"
    );
    let event = &events[0];
    let current = session.undo().cursor().unwrap();
    assert_eq!(
        current.head.generation(),
        undone.current_head.generation() + 1
    );
    assert_eq!(event.seq, 1);
    assert_eq!(event.kind, TransactionKind::Action);
    assert_eq!(event.operation_id, operation);
    assert_eq!(event.resulting_head, Some(current.head));
    assert!(event.changed_record_count > 0);
}

fn pins(home: &BoardHome) -> Vec<PinId> {
    let serial = worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::new(Some(32 << 20)),
        worth_execution::CancellationSource::new().token(),
        None,
    );
    let request = worth_execution::ExecutionRequest::serial(&serial);
    let page = home
        .storage()
        .frontier_pins()
        .unwrap()
        .list(&request, None, NonZeroUsize::new(8).unwrap())
        .unwrap();
    assert!(page.next_after().is_none(), "the test has few pins");
    page.pins().to_vec()
}

fn on_each_medium(label: &str, court: impl Fn(&BoardHome)) {
    court(&program::open_memory());
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("scope-access-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    let home = open(&path);
    court(&home);
    home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap()
        .reclaim();
    std::fs::remove_dir_all(path).unwrap();
}

//! A navigated Directory Home can author new Signal truth from its selected point.
use super::*;

#[test]
fn a_directory_signal_edit_commits_after_undo_live_and_after_cold_reopen() {
    let edit = |desk: &Desk| {
        let session = desk.session();
        let request = session.fresh_scope();
        let graph = desk.home.runtime().runtime();
        let publication =
            graph.prepare_signal_only_publication_for_test(desk.home.active_branch(), &request)();
        publication
            .commit()
            .basis()
            .signal_basis()
            .observation()
            .generation()
            .get()
    };
    for reopen in [false, true] {
        let desk = Desk::open(Some(home_path(if reopen {
            "signal-edit-reopened"
        } else {
            "signal-edit-live"
        })));
        desk.labelled("Base", "bolt", Edit::Receive(1));
        let original = desk.cursor().head;
        let tip_signal_generation = edit(&desk);
        let undone = desk.undone();
        assert_eq!(undone.current_head.generation(), original.generation() + 2);
        let desk = if reopen { desk.reopened() } else { desk };
        assert!(desk.cursor().can_redo);
        assert!(edit(&desk) > tip_signal_generation);
        assert_eq!(desk.cursor().head.generation(), original.generation() + 3);
        assert!(!desk.cursor().can_redo);
        let desk = desk.reopened();
        assert_eq!(desk.cursor().head.generation(), original.generation() + 3);
    }
}

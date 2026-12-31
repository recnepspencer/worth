use super::*;

#[test]
fn reopen_before_checkpoint_allows_revoking_a_newly_co_disclosed_owner_grant() {
    in_directory("owner-add-class", |path| {
        let note = EntityId::new(NoteBeforeClass::ENTITY.table(), 1, 0);
        let note_target = GrantTarget::Entity(note);
        let [_, branch] = grants();
        let read = Rights::of(&[Ability::Read]);
        let (created, _) = worth_query_open::HomeBuilder::<RolloutBeforeClass>::directory(
            path,
            CreateOnly,
            config(HOME),
        )
        .initial_owner(b"owner", [branch, (note_target, read)])
        .open()
        .unwrap();
        drop(created);

        let (reopened, report) = worth_query_open::HomeBuilder::<RolloutAfterClass>::directory(
            path,
            ExistingOnly,
            config(HOME).rollout(RolloutPosture::Ratchet),
        )
        .open()
        .unwrap();
        assert!(!report.from_checkpoint);
        assert_eq!(report.replayed, 1);
        assert_eq!(
            worth_query_ops::OpsHome::new(&reopened)
                .reconciliation_status()
                .unwrap()
                .pending,
            vec![MAIN]
        );
        let refusal = worth_query_ops::OpsHome::new(&reopened)
            .reconcile_branch(MAIN)
            .unwrap_err();
        assert_eq!(refusal.spec().code, "REL_CO_DISCLOSED_GRANT");

        let installed = reopened
            .govern_read(|tx| tx.list_grants(note_target))
            .unwrap();
        assert_eq!(installed.len(), 1);
        let feed = worth_query_ops::OpsHome::new(&reopened)
            .diagnostics()
            .subscribe_transactions()
            .unwrap();
        reopened
            .govern(|tx| tx.revoke(note_target, installed[0].id()))
            .unwrap();
        let receipt = worth_query_ops::OpsHome::new(&reopened)
            .reconcile_branch(MAIN)
            .unwrap();
        let events = feed.poll().unwrap().unwrap();
        assert!(!receipt.changed());
        assert_eq!(events.len(), 1, "only revocation changed the home");
        assert!(events[0].commit.is_none() && events[0].lsn > 0);
        assert!(worth_query_ops::OpsHome::new(&reopened)
            .reconciliation_status()
            .unwrap()
            .pending
            .is_empty());
    });
}

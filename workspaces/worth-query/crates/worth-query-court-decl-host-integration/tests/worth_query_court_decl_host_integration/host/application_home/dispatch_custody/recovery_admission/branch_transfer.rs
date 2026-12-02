//! A recovery claim stays with its original branch until disposed or reconciled.
use super::*;
use worth_query_host::facade::branches::{
    BranchAuditOperation, BranchDenial, BranchName, CherryPickParent, MergeDenial, MergeOutcome,
    PreviewOutcome, RefSpec,
};
use worth_query_host::facade::{
    WorthQueryApplicationHomeLocation as Location, WorthQueryHostSession,
    WorthQueryUserFacingRefusal,
};

const ORIGINAL: u64 = 0x8581;

type Session<'a> = WorthQueryHostSession<'a, DispatchHomeSchema, DispatchHomeProgram>;

fn owner(home: &Home) -> Session<'_> {
    let (_, scope) = pending_support::scope();
    let principal = identity::inspection_authentication::authenticate(
        home.primary_graph().installed_schema(),
        &scope,
    );
    home.session(principal)
}

#[test]
fn memory_and_directory_transfer_wait_for_the_original_recovery_claim() {
    for directory in [false, true] {
        let owners = Owners::new();
        let lease = checkpoint_capture::lease(128 << 20);
        let execution = worth_execution::ExecutionRequest::leased(&lease);
        let (home, _) = owners.open_at(
            if directory {
                Location::Directory(owners.location.clone())
            } else {
                Location::MemoryOnly
            },
            execution,
            true,
            &[Outcome::LostResponse, Outcome::Completed],
        );
        // Keeps the commit the effect's commit is reverted against.
        let before = owner(&home);
        let main = before.branch();
        before
            .branches()
            .create_branch(
                main,
                &BranchName::new("before-effect").unwrap(),
                before.branches().observe(main).unwrap().revision(),
            )
            .unwrap();
        drop(before);
        let original = emit(&home, ORIGINAL);
        let handle = mint(&home, &original);
        let name = BranchName::new("candidate").unwrap();
        let session = owner(&home);
        let main = session.branch();
        let branches = session.branches();
        let revision = branches.observe(main).unwrap().revision();
        let candidate = branches
            .create_branch(main, &name, revision)
            .unwrap()
            .branch();
        owner(&home)
            .on_branch(candidate)
            .run_with_key(NotifyAccountBalance { balance: 73 }, &0x8582)
            .unwrap();
        refuse_transfers(&home, &name);

        drop(session);
        drop(original);
        let home = if directory {
            close(home, &execution);
            let (home, _) = owners.open(execution, false, &[]);
            refuse_transfers(&home, &name);
            drop(handle);
            let handle = recover(&home, ORIGINAL);
            admitted(&home, ORIGINAL, |phase, admission, _, _| {
                let authority = home
                    .primary_graph()
                    .admit_recovery_effect_authority(&handle, admission)
                    .unwrap();
                dispose_recovery_handle(phase, handle, &authority).unwrap();
            });
            home
        } else {
            drop(handle);
            home
        };

        let session = owner(&home);
        let main = session.branch();
        let branches = session.branches();
        let candidate = branches.branch(&name).unwrap().unwrap();
        let revision = branches.observe(main).unwrap().revision();
        let refused = branches.revert_commit(
            main,
            revision,
            &RefSpec::Head(main),
            CherryPickParent::Single,
        );
        assert!(
            matches!(
                refused,
                Err(BranchDenial::Merge(MergeDenial::ExternalEffectCannotRewind))
            ),
            "disposed custody still leaves the original outbound effect: {refused:?}"
        );
        let PreviewOutcome::Preview(preview) =
            branches.preview_merge(main, candidate.branch()).unwrap()
        else {
            panic!("the candidate has an authored balance change");
        };
        assert!(matches!(
            branches
                .merge(main, candidate.branch(), preview.review().unwrap())
                .unwrap(),
            MergeOutcome::Merged { .. },
        ));
        drop(session);
        close(home, &execution);
    }
}

fn refuse_transfers(home: &Home, name: &BranchName) {
    let session = owner(home);
    let main = session.branch();
    let branches = session.branches();
    let candidate = branches.branch(name).unwrap().unwrap();
    let revision = branches.observe(main).unwrap().revision();
    let PreviewOutcome::Preview(preview) =
        branches.preview_merge(main, candidate.branch()).unwrap()
    else {
        panic!("the candidate changes the balance");
    };
    let refused = [
        branches
            .merge(main, candidate.branch(), preview.review().unwrap())
            .unwrap_err(),
        branches
            .fast_forward(candidate.branch(), candidate.revision())
            .unwrap_err(),
        branches
            .revert_commit(
                main,
                revision,
                &RefSpec::Head(main),
                CherryPickParent::Single,
            )
            .unwrap_err(),
    ];
    for denial in refused {
        assert!(
            denial
                .user_summary()
                .code()
                .is_some_and(|code| code.ends_with("aftermath_unsettled")),
            "{denial:?}"
        );
    }
    assert_eq!(branches.observe(main).unwrap().revision(), revision);
    let audit = branches.audit_log(None, 64).unwrap();
    for operation in [
        BranchAuditOperation::Merge,
        BranchAuditOperation::FastForward,
        BranchAuditOperation::RevertCommit,
    ] {
        assert!(audit.iter().any(|entry| {
            entry.operation() == Some(operation)
                && entry
                    .refusal_code()
                    .is_some_and(|code| code.ends_with("aftermath_unsettled"))
        }));
    }
}

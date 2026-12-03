//! Prove that fork ingress and prepared writebacks cannot publish on a new root.
use super::*;
use worth_query_host::facade::{
    application_entry::WorthQueryGovernedReadAccess,
    branches::{BranchDenial, BranchName, MergeDenial, MergeOutcome, PreviewOutcome},
    forks::{AuthContext, ForkDenial, ForkSpec},
    product::WorthQueryApplicationProductBranchCloseDenial,
};
use worth_query_testkit_certification_operation::facade::certification::source_only::capability::readback::ReadBinding;

fn on_each_medium(name: &str, court: impl Fn(&Home, &Contacts)) {
    let path = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("resource-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    for location in [
        WorthQueryApplicationHomeLocation::MemoryOnly,
        WorthQueryApplicationHomeLocation::Directory(path.clone()),
    ] {
        let directory = matches!(&location, WorthQueryApplicationHomeLocation::Directory(_));
        let serial = worth_execution::SerialRequest::from_memory(
            worth_execution::SerialMemoryBudget::new(Some(256 << 20)),
            worth_execution::CancellationSource::new().token(),
            None,
        );
        let execution = worth_execution::ExecutionRequest::serial(&serial);
        let contacts = Arc::new(Contacts::default());
        let home = with_bootstrap_advancement_from_request(execution, |phase| {
            request_at(location, contacts.clone(), Arc::new(AtomicUsize::new(0)))
                .open_in_advancement(&phase)
        })
        .unwrap()
        .unwrap();
        court(&home, &contacts);
        if directory {
            home.close(&execution).unwrap().reclaim();
        }
    }
}

#[test]
fn discard_waits_for_the_original_resource_and_fences_late_ingress() {
    on_each_medium("fork-custody", |home, contacts| {
        let scope = request_scope();
        let owner = authenticate(home, 1, &scope);
        let session = home.session(&owner);
        let before = *session.pin_snapshot().unwrap().selected_commit();
        let fork = session
            .branches()
            .fork_environment(ForkSpec::sandbox("resource-fork"))
            .unwrap();
        let mut pending = fork
            .session(&owner, &scope)
            .unwrap()
            .resources()
            .with_request(|resources| {
                resources
                    .start::<Resource>(41)
                    .map_err(|stop| stop.into_parts().1)
            })
            .unwrap()
            .unwrap();
        assert_eq!(contacts.resource.counts(), (1, 0, 0));
        let auth = AuthContext::new(&owner, &scope);
        let fork = match fork.discard(&auth) {
            Err((
                fork,
                ForkDenial::BranchClose(
                    WorthQueryApplicationProductBranchCloseDenial::ObligationUnsettled,
                ),
            )) => fork,
            _ => panic!("discard must leave live work with its original owner"),
        };
        fork.session(&owner, &scope)
            .unwrap()
            .resources()
            .close_occurrence(&mut pending)
            .unwrap();
        fork.discard(&auth).map_err(|(_, cause)| cause).unwrap();
        assert!(contacts.resource.send(0, 99).is_err());
        assert_eq!(contacts.resource.counts(), (1, 0, 1));
        assert_eq!(*session.pin_snapshot().unwrap().selected_commit(), before);
        assert_eq!(
            session
                .query(ReadRetention {
                    identity: DOCUMENT_IDENTITY.to_owned()
                })
                .unwrap()[0]
                .retention_days,
            7
        );
    });
}

#[test]
fn merge_and_fast_forward_require_resources_to_settle_where_they_started() {
    on_each_medium("transfer-custody", |home, contacts| {
        let scope = request_scope();
        let owner = authenticate(home, 1, &scope);
        let session = home.session(&owner);
        let branches = session.branches();
        let main = session.branch();
        let cut = |name| {
            let at = branches.observe(main).unwrap().revision();
            branches
                .create_branch(main, &BranchName::new(name).unwrap(), at)
                .unwrap()
                .branch()
        };
        let edit = |branch, days, key| {
            session
                .clone()
                .on_branch(branch)
                .run_governed_with_key(
                    Original {
                        input: SetRetentionInput {
                            identity: DOCUMENT_IDENTITY.to_owned(),
                            retention_days: days,
                        },
                    },
                    &key,
                )
                .unwrap();
        };
        let incoming = cut("incoming");
        edit(incoming, 8, 11);
        let side = session.clone().on_branch(incoming);
        let mut pending = side
            .resources()
            .with_request(|resources| {
                resources
                    .start::<Resource>(41)
                    .map_err(|stop| stop.into_parts().1)
            })
            .unwrap()
            .unwrap();
        assert!(matches!(
            branches.preview_merge(main, incoming),
            Err(BranchDenial::Merge(MergeDenial::ObligationUnsettled))
        ));
        side.resources().close_occurrence(&mut pending).unwrap();
        let PreviewOutcome::Preview(plan) = branches.preview_merge(main, incoming).unwrap() else {
            panic!("settled branch produces a merge preview");
        };
        assert!(matches!(
            branches
                .merge(main, incoming, plan.review().unwrap())
                .unwrap(),
            MergeOutcome::Merged { .. }
        ));

        let next = cut("candidate");
        edit(next, 9, 12);
        let at = branches.observe(next).unwrap().revision();
        let access = WorthQueryGovernedReadAccess::new(
            metadata::ResourceDisclosure::reference(),
            metadata::InspectResource::reference(),
            metadata::MetadataInput {
                identity: DOCUMENT_IDENTITY.to_owned(),
            },
        );
        let (staged, mut handle) = session
            .resources()
            .with_request(|resources| {
                let mut handle = resources
                    .start::<Resource>(42)
                    .map_err(|stop| stop.into_parts().1)
                    .unwrap();
                contacts.resource.send(1, 99).unwrap();
                resources.advance(&mut handle).unwrap();
                let proof = session
                    .admit_read_access::<ReadBinding, _, _, _>(&access)
                    .unwrap();
                let staged = resources
                    .prepare_result_writeback_governed(&handle.receipt(), proof, None, effect)
                    .unwrap()
                    .unwrap();
                (staged, handle)
            })
            .unwrap();
        assert!(matches!(
            branches.fast_forward(next, at),
            Err(BranchDenial::FastForward(_))
        ));
        session.resources().close_occurrence(&mut handle).unwrap();
        assert_eq!(branches.fast_forward(next, at).unwrap(), main);

        let now = home.session(&owner);
        let before = *now.pin_snapshot().unwrap().selected_commit();
        let authority = now.truth_writeback_authority(mutation, |_| false).unwrap();
        assert!(authority.writeback_resource(&staged).rejected().is_some());
        assert_eq!(*now.pin_snapshot().unwrap().selected_commit(), before);
        assert_eq!(
            now.query(ReadRetention {
                identity: DOCUMENT_IDENTITY.to_owned()
            })
            .unwrap()[0]
                .retention_days,
            9
        );
    });
}

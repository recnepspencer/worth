//! A managed Parent loses read authority when its backing grant is revoked.
use std::{
    future::Future,
    sync::{mpsc, Arc, Mutex},
    task::{Context, Poll, Wake, Waker},
    time::Duration,
};

use worth_query_decl::facade::{WorthManagedIndex, WorthQuery, WorthQueryRow};
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionClock,
    application_entry::{WorthQueryApplicationRequestQueryDenial, WorthQueryGovernedReadAccess},
    branches::{BranchDenial, BranchName, MergeOutcome, PreviewOutcome},
    primary_graph::BridgeLiveSubscriptionWake,
    shared_access::ScopeAccess,
    WorthQueryTypedManagedIndexRefreshDenial,
};

use super::{
    identity, program,
    schema::{project_access, BoardSchema, Desktop, Project, ProjectDirectory, ProjectRow, NS},
    shared::RenameProject,
    ALICE, PROJECT,
};

// The stock Source exposes the public identifier and listing. The name is governed.
#[derive(Clone, Debug, WorthQueryRow)]
#[worth_query(schema = BoardSchema, root = Project, namespace = NS, member)]
pub struct ProjectKeyRow {
    #[worth_query(field = ProjectRow::COL.project_id)]
    pub id: String,
    #[worth_query(field = ProjectRow::COL.listing)]
    pub listing: String,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = BoardSchema, context = Desktop, namespace = NS, member,
    result = ProjectKeyRow, public = true, root = Project, scope = ProjectRow::COL.project_id, root_path(ProjectDirectory), limits = 1,
)]
pub struct ProjectIndexSource {
    #[worth_query(scope)]
    pub project: String,
}

#[derive(WorthManagedIndex)]
#[worth_index(
    schema = BoardSchema, record = Project, source = ProjectIndexSourceBinding, probe = String,
    kind = text_prefix(ProjectKeyRow::id()), namespace = "scope.access.dx.key-index", version = 1,
)]
pub struct ProjectKeyIndex;

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = BoardSchema, context = Desktop, namespace = NS, member,
    scope = ProjectRow::COL.project_id, public = true, managed_index = ProjectKeyIndex, lanes = OneShotAndLive, limits = 1,
    disclosure = project_access::disclosure(), disclose_by = project_access::scope_view(),
)]
pub struct FindSharedProject {
    #[worth_query(scope)]
    pub project: String,
    #[worth_query(probe)]
    pub prefix: String,
}

#[test]
fn governed_managed_watch_rechecks_its_grant_on_refresh() {
    let home = program::open_memory();
    let clock = WorthQueryAdmissionClock::system();
    let session = home.local_session(program::local(ALICE), &clock).unwrap();
    let intent = || FindSharedProject {
        project: PROJECT.into(),
        prefix: String::new(),
    };
    let capability = project_access::ScopeReadCapability::reference();
    let operation = project_access::ScopeReadOperation::reference();
    let access = || WorthQueryGovernedReadAccess::new(capability, operation, PROJECT.to_owned());

    let grant = home
        .shared_access()
        .grant_scope_access(
            PROJECT.to_owned(),
            identity(ALICE),
            ScopeAccess::ReadAndWatch,
        )
        .unwrap();
    session
        .ensure_index_ready_governed(intent(), capability, operation, PROJECT.to_owned())
        .unwrap();
    let mut watch = session
        .live()
        .watch_governed(intent(), access(), None, None)
        .unwrap();
    let [row] = watch.current().unwrap() else {
        panic!("the granted Parent starts with one indexed row");
    };
    assert_eq!(row.id, PROJECT);
    assert!(watch
        .refresh(&session)
        .expect("the grant is still active")
        .is_none());
    home.shared_access()
        .revoke_scope_access(grant.id())
        .unwrap();
    assert!(matches!(
        watch.refresh(&session),
        Err(WorthQueryTypedManagedIndexRefreshDenial::Query(
            WorthQueryApplicationRequestQueryDenial::CapabilityAdmission(_)
        ))
    ));
    assert!(watch.current().is_none());
    watch.close().unwrap();
}

/// Synchronously enter the same Home from a different thread and wait for it.
struct ReenterHome {
    start: mpsc::Sender<()>,
    finished: Mutex<mpsc::Receiver<()>>,
}

impl Wake for ReenterHome {
    fn wake(self: Arc<Self>) {
        self.start.send(()).unwrap();
        self.finished
            .lock()
            .unwrap()
            .recv_timeout(Duration::from_secs(5))
            .expect("managed publication releases branch custody before waking consumers");
    }
}

#[test]
fn governed_watch_delivers_merge_updates_and_rechecks_a_merged_revocation() {
    let directory = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("governed-watch-merge-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    for path in [None, Some(directory.as_path())] {
        let home = path.map_or_else(program::open_memory, program::open);
        let clock = WorthQueryAdmissionClock::system();
        let reader = home.local_session(program::local(ALICE), &clock).unwrap();
        let editor = || home.session(program::owner(&home));
        let grant = home
            .shared_access()
            .grant_scope_access(
                PROJECT.to_owned(),
                identity(ALICE),
                ScopeAccess::ReadAndWatch,
            )
            .unwrap();
        let edit = editor();
        let main = edit.branch();
        let branches = edit.branches();
        let fork = |name| {
            branches
                .create_branch(
                    main,
                    &BranchName::new(name).unwrap(),
                    branches.observe(main).unwrap().revision(),
                )
                .unwrap()
                .branch()
        };
        let merge = |side| {
            let PreviewOutcome::Preview(preview) = branches.preview_merge(main, side).unwrap()
            else {
                panic!("source changes must reach the target");
            };
            assert!(matches!(
                branches
                    .merge(main, side, preview.review().unwrap())
                    .unwrap(),
                MergeOutcome::Merged { .. }
            ));
        };
        let listing = fork("listing");
        editor()
            .on_branch(listing)
            .run_with_key(
                RenameProject {
                    project: PROJECT.into(),
                    name: "Launch".into(),
                    listing: "listed".into(),
                },
                &1_u64,
            )
            .unwrap();
        super::rename(&home, "Second parent");
        let intent = || FindSharedProject {
            project: PROJECT.into(),
            prefix: String::new(),
        };
        let capability = project_access::ScopeReadCapability::reference();
        let operation = project_access::ScopeReadOperation::reference();
        let access = WorthQueryGovernedReadAccess::new(capability, operation, PROJECT.to_owned());
        reader
            .ensure_index_ready_governed(intent(), capability, operation, PROJECT.to_owned())
            .unwrap();
        let wake = Arc::new(BridgeLiveSubscriptionWake::default());
        let mut watch = reader
            .live()
            .watch_governed(intent(), access, None, Some(Arc::clone(&wake)))
            .unwrap();
        assert_eq!(watch.current().unwrap()[0].listing, "draft");
        assert!(watch.refresh(&reader).unwrap().is_none());
        let PreviewOutcome::Preview(listing_preview) =
            branches.preview_merge(main, listing).unwrap()
        else {
            panic!("the listing must reach the target");
        };
        let review = listing_preview.review().unwrap();
        let generation = wake.generation();
        std::thread::scope(|scope| {
            let (start, started) = mpsc::channel();
            let (finish, finished) = mpsc::channel();
            let waker = Waker::from(Arc::new(ReenterHome {
                start,
                finished: Mutex::new(finished),
            }));
            let mut changed = std::pin::pin!(wake.changed_since(generation));
            assert!(changed
                .as_mut()
                .poll(&mut Context::from_waker(&waker))
                .is_pending());
            let home = &home;
            scope.spawn(move || {
                started
                    .recv_timeout(Duration::from_secs(10))
                    .expect("merge wakes the governed consumer");
                let editor = home.session(program::owner(home));
                let branches = editor.branches();
                assert!(matches!(
                    branches.merge(main, listing, review),
                    Err(BranchDenial::Moved)
                ));
                finish.send(()).unwrap();
            });
            assert!(matches!(
                branches.merge(main, listing, review).unwrap(),
                MergeOutcome::Merged { .. }
            ));
            assert!(matches!(
                changed.as_mut().poll(&mut Context::from_waker(&waker)),
                Poll::Ready(_)
            ));
        });
        watch
            .refresh(&reader)
            .unwrap()
            .expect("the governed watch delivers the merged update");
        assert_eq!(watch.current().unwrap()[0].listing, "listed");

        let revoking = fork("revoking");
        editor()
            .on_branch(revoking)
            .run_with_key(
                project_access::RevokeScopeAccess {
                    grant_id: grant.id().as_str().to_owned(),
                },
                &1_u64,
            )
            .unwrap();
        editor()
            .run_with_key(
                RenameProject {
                    project: PROJECT.into(),
                    name: "After listing".into(),
                    listing: "listed".into(),
                },
                &2_u64,
            )
            .unwrap();
        merge(revoking);
        assert!(matches!(
            watch.refresh(&reader),
            Err(WorthQueryTypedManagedIndexRefreshDenial::Query(
                WorthQueryApplicationRequestQueryDenial::CapabilityAdmission(_)
            ))
        ));
        assert!(watch.current().is_none());
        watch.close().unwrap();
    }
}

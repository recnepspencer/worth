//! Merging branches whose commits ran a workflow: enrolled a document, proposed,
//! assessed and approved it, on a Memory Home and on a Directory Home reopened
//! after the merge.
use super::session_requests::{self, Original};
use super::*;
use worth_query_host::facade::branches::{
    BranchDenial, BranchName, ConflictKind, ConflictSubject, ConflictValues, MergeDenial,
    MergeOutcome, MergePreview, MergePreviewConflict, PreviewOutcome, RefSpec, SemanticChange,
    WorkflowChange,
};
use worth_query_host::facade::product::WorthQueryProductBranch as Branch;

mod carried;
mod definitions;
mod disclosed;
mod diverged;
mod ended;
mod grant_stale;
mod merged_again;
mod patched;
mod seeded_run;
mod stale_evidence;
mod steps;
mod unperformed;
mod workspace_navigation_court;

/// A Home whose `main` holds the reviewed definition, and a branch cut from it.
struct Lane {
    home: Home,
    authentication: CertificationAuthenticationOwner,
    location: Location,
    trusted: std::sync::Arc<ControlledTime>,
    definition: PublishedWorkflowDefinitionRef,
    target: TargetNode,
}

/// One enrolled document.
#[derive(Clone)]
struct Enrolled {
    instance: PublishedWorkflowInstanceRef,
    original: Original,
}

/// Run `court` on a Memory Home and on a Directory Home.
fn on_each_medium(court: impl Fn(Lane)) {
    court(Lane::open(Location::MemoryOnly));
    court(Lane::open(Location::Directory(
        super::super::super::fixture::location(),
    )));
}

impl Lane {
    fn open(location: Location) -> Self {
        let trusted = trusted_now();
        let (home, authentication) = open(&location, &trusted);
        let (operator, _) = principals(&home);
        let (definition, target) = session_requests::publish(&home, &home.session(&operator), 4001);
        Self {
            home,
            authentication,
            location,
            trusted,
            definition,
            target,
        }
    }

    /// Close a Directory Home and open what it recorded. A Memory Home is returned
    /// as it is.
    fn reopened(self) -> Self {
        if !self.home.is_directory() {
            return self;
        }
        drop(self.authentication);
        self.home
            .close_with(WorthQueryHomeCloseOptions::DEFAULT)
            .unwrap()
            .reclaim();
        let (home, authentication) = open(&self.location, &self.trusted);
        Self {
            home,
            authentication,
            ..self
        }
    }

    fn close(self) {
        drop(self.authentication);
        if self.home.is_directory() {
            self.home
                .close_with(WorthQueryHomeCloseOptions::DEFAULT)
                .unwrap()
                .reclaim();
        }
    }

    /// Run `body` in the operator's session on `branch`.
    fn on<T>(&self, branch: Branch, body: impl FnOnce(&Session<'_>) -> T) -> T {
        let (operator, _) = principals(&self.home);
        body(&self.home.session(&operator).on_branch(branch))
    }

    fn main(&self) -> Branch {
        self.home.primary_graph().current_world()
    }

    fn cut(&self, name: &str) -> Branch {
        self.on(self.main(), |session| {
            let branches = session.branches();
            let head = branches.observe(self.main()).unwrap();
            let name = BranchName::new(name).unwrap();
            branches
                .create_branch(self.main(), &name, head.revision())
                .unwrap()
                .branch()
        })
    }

    fn branch(&self, name: &str) -> Branch {
        self.on(self.main(), |session| {
            let name = RefSpec::Branch(BranchName::new(name).unwrap());
            session.branches().resolve_ref(&name).unwrap().branch()
        })
    }

    /// Where the enrolled document's workflow stands on `branch`.
    fn frontier(&self, branch: Branch, original: &Original) -> Frontier {
        let (_, reviewer) = principals(&self.home);
        let session = self.home.session(&reviewer).on_branch(branch);
        let snapshot = session.pin_snapshot().unwrap();
        frontier_at(
            &snapshot,
            self.home
                .workflow_vocabulary::<GovernedDocumentWorkflow>()
                .unwrap(),
            original,
        )
    }

    fn preview(&self, into: Branch, from: Branch) -> Result<PreviewOutcome, BranchDenial> {
        self.on(self.main(), |session| {
            session.branches().preview_merge(into, from)
        })
    }

    fn merge(&self, into: Branch, from: Branch) -> Result<MergeOutcome, BranchDenial> {
        match self.preview(into, from)? {
            PreviewOutcome::AlreadyCurrent => Ok(MergeOutcome::AlreadyCurrent),
            PreviewOutcome::Preview(preview) => self.on(self.main(), |session| {
                let review = preview.review().expect("a whole preview");
                session.branches().merge(into, from, review)
            }),
        }
    }

    /// Merge what must have no conflict, which the preview must already say.
    fn merged(&self, into: Branch, from: Branch) -> MergePreview {
        match self.preview(into, from) {
            Ok(PreviewOutcome::Preview(preview)) => {
                assert!(preview.conflicts().is_empty(), "{:?}", preview.conflicts());
            }
            other => panic!("the preview decides: {other:?}"),
        }
        match self.merge(into, from) {
            Ok(MergeOutcome::Merged { merged, .. }) => merged,
            other => panic!("the branches merge: {other:?}"),
        }
    }

    /// Merge what must conflict, once, and prove that nothing moved.
    fn conflict(&self, into: Branch, from: Branch) -> MergePreviewConflict {
        let revision = || {
            self.on(self.main(), |session| {
                session.branches().observe(into).unwrap().revision()
            })
        };
        let before = revision();
        let refused = match self.merge(into, from) {
            Ok(MergeOutcome::Conflicted(preview)) => preview.conflicts().to_vec(),
            other => panic!("the branches conflict: {other:?}"),
        };
        assert_eq!(revision(), before, "a conflict moves nothing");
        match self.preview(into, from) {
            Ok(PreviewOutcome::Preview(preview)) => assert_eq!(preview.conflicts(), refused),
            other => panic!("the preview decides: {other:?}"),
        }
        let [conflict] = refused.as_slice() else {
            panic!("one conflict: {refused:?}");
        };
        conflict.clone()
    }
}

/// The workflow changes a merge or a diff reports.
fn workflow_changes(changes: &[SemanticChange]) -> Vec<(String, WorkflowChange)> {
    let of = |change: &SemanticChange| match change {
        SemanticChange::Workflow {
            workflow, change, ..
        } => Some((workflow.clone(), *change)),
        _ => None,
    };
    changes.iter().filter_map(of).collect()
}

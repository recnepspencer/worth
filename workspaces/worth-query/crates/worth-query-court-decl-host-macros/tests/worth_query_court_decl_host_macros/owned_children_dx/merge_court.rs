//! Branch reconciliation of a sketch, its keyed elements and their marks.
use std::{
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

use worth_query_host::facade::{
    branches::{
        BranchName, CherryPickOptions, CherryPickParent, ConflictKind, MergeOutcome, PatchOutcome,
        PreviewOutcome, RecordChange, RefSpec, SemanticChange,
    },
    product::WorthQueryProductBranch as Branch,
    WorthQueryHomeCloseOptions, WorthQueryHostSession,
};

use super::{
    handler,
    ownership_evidence::{owners_in, record_ownership_trace},
    program::{self, SketchHome, SketchProgram},
    schema::SketchSchema,
    *,
};

struct Drawing {
    home: SketchHome,
    clock: WorthQueryAdmissionClock,
    path: Option<PathBuf>,
}

impl Drawing {
    fn on_each_medium(label: &str, court: impl Fn(Self)) {
        let clock = WorthQueryAdmissionClock::system();
        court(Self {
            home: open_memory(&clock),
            clock: clock.clone(),
            path: None,
        });
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("owned-merge-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        court(Self {
            home: program::open(&path, &clock),
            clock,
            path: Some(path),
        });
    }

    fn reopened(self) -> Self {
        let Some(path) = self.path else {
            return self;
        };
        self.home
            .close_with(WorthQueryHomeCloseOptions::DEFAULT)
            .unwrap();
        Self {
            home: program::open(&path, &self.clock),
            clock: self.clock,
            path: Some(path),
        }
    }

    fn session(&self) -> WorthQueryHostSession<'_, SketchSchema, SketchProgram> {
        self.home.session(owner(&self.home, &self.clock))
    }

    fn branch(&self, name: &str) -> Branch {
        self.session()
            .branches()
            .resolve_ref(&RefSpec::Branch(BranchName::new(name).unwrap()))
            .unwrap()
            .branch()
    }

    fn cut(&self, branch: Branch, name: &str) -> Branch {
        let session = self.session();
        let branches = session.branches();
        let head = branches.observe(branch).unwrap();
        branches
            .create_branch(branch, &BranchName::new(name).unwrap(), head.revision())
            .unwrap()
            .branch()
    }

    fn edit(&self, branch: Branch, sketch: u64, verb: Verb) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let key = NEXT.fetch_add(1, Ordering::Relaxed);
        self.session()
            .on_branch(branch)
            .run_with_key(EditSketch { sketch, verb }, &key)
            .unwrap();
    }

    fn add(&self, branch: Branch, key: &str) {
        self.edit(
            branch,
            1,
            Verb::Add {
                keys: vec![key.to_owned()],
                marked: true,
            },
        );
    }

    fn assert_tree(&self, branch: Branch, keys: &[&str]) {
        self.edit(branch, 1, Verb::List);
        assert_eq!(handler::observed().keys, keys);
        self.edit(branch, 2, Verb::List);
        assert!(handler::observed().keys.is_empty());
        self.edit(
            branch,
            2,
            Verb::Census {
                keys: keys.iter().map(|key| (*key).to_owned()).collect(),
            },
        );
        let live = handler::observed();
        assert_eq!((live.elements, live.marks), (keys.len(), keys.len()));
    }

    fn merge(&self, target: Branch, source: Branch) -> MergeOutcome {
        let session = self.session();
        let branches = session.branches();
        let PreviewOutcome::Preview(preview) = branches.preview_merge(target, source).unwrap()
        else {
            panic!("the source changed");
        };
        branches
            .merge(target, source, preview.review().unwrap())
            .unwrap()
    }

    fn commit(&self, branch: Branch) -> RefSpec {
        RefSpec::History(
            self.session()
                .on_branch(branch)
                .branches()
                .disclose_head(branch)
                .unwrap(),
        )
    }
}

#[test]
fn a_deleted_owner_conflicts_with_amendments_and_new_descendants() {
    Drawing::on_each_medium("delete", |drawing| {
        let main = drawing.session().branch();
        drawing.add(main, "amended");
        let deleting = drawing.cut(main, "deleting");
        drawing.edit(deleting, 1, Verb::DeleteSketch);
        drawing.edit(
            main,
            1,
            Verb::Annotate {
                key: "amended".to_owned(),
            },
        );
        drawing.add(main, "new");

        let drawing = drawing.reopened();
        let (main, deleting) = (drawing.session().branch(), drawing.branch("deleting"));
        let before = drawing
            .session()
            .branches()
            .observe(main)
            .unwrap()
            .revision();
        let MergeOutcome::Conflicted(preview) = drawing.merge(main, deleting) else {
            panic!("deleting the owner took a concurrent child amendment");
        };
        assert!(preview
            .conflicts()
            .iter()
            .any(|conflict| conflict.kind() == ConflictKind::ModifyDelete));
        assert!(preview
            .conflicts()
            .iter()
            .any(|conflict| conflict.kind() == ConflictKind::EndpointRetired));
        assert_eq!(
            drawing
                .session()
                .branches()
                .observe(main)
                .unwrap()
                .revision(),
            before
        );
        drawing.assert_tree(main, &["amended", "new"]);
    });
}

#[test]
fn divergent_reparents_cannot_split_the_child_between_two_owners() {
    Drawing::on_each_medium("reparent", |drawing| {
        let main = drawing.session().branch();
        drawing.add(main, "element");
        let side = drawing.cut(main, "reparenting");
        let move_to = |sketch| Verb::Move {
            key: "element".to_owned(),
            sketch,
        };
        drawing.edit(main, 1, move_to(2));
        drawing.edit(side, 1, move_to(3));

        let drawing = drawing.reopened();
        let main = drawing.session().branch();
        let side = drawing.branch("reparenting");
        let before = drawing
            .session()
            .branches()
            .observe(main)
            .unwrap()
            .revision();
        let MergeOutcome::Conflicted(preview) = drawing.merge(main, side) else {
            panic!("the child was allowed to have two owners");
        };
        assert!(preview
            .conflicts()
            .iter()
            .any(|conflict| conflict.kind() == ConflictKind::PostMergeInvariant));
        assert_eq!(
            drawing
                .session()
                .branches()
                .observe(main)
                .unwrap()
                .revision(),
            before
        );
        for (sketch, keys) in [(1, &[][..]), (2, &["element"][..]), (3, &[][..])] {
            drawing.edit(main, sketch, Verb::List);
            assert_eq!(handler::observed().keys, keys);
        }
    });
}

#[test]
fn a_two_parent_cascade_reverts_into_a_complete_restored_tree() {
    Drawing::on_each_medium("restore", |drawing| {
        let main = drawing.session().branch();
        drawing.add(main, "first");
        let deleting = drawing.cut(main, "deleting");
        drawing.edit(deleting, 1, Verb::DeleteSketch);
        drawing.edit(main, 2, Verb::Stamp);
        drawing.cut(main, "before-merge");
        let source_parent = drawing.commit(deleting);
        assert!(matches!(
            drawing.merge(main, deleting),
            MergeOutcome::Merged { .. }
        ));
        let merge = drawing.commit(main);
        drawing.cut(main, "merge");

        let drawing = drawing.reopened();
        let main = drawing.session().branch();
        let session = drawing.session();
        let branches = session.branches();
        let before = branches.observe(main).unwrap().revision();
        let deleting = drawing.branch("deleting");
        let source_revision = branches.observe(deleting).unwrap().revision();
        let second_parent = branches
            .cherry_pick(
                deleting,
                source_revision,
                &merge,
                CherryPickParent::Mainline(1),
                CherryPickOptions::default(),
            )
            .unwrap();
        assert!(
            matches!(second_parent, PatchOutcome::Applied { .. }),
            "{second_parent:?}"
        );
        let picked = drawing.commit(deleting);
        let source_session = drawing.session().on_branch(deleting);
        let changes = source_session
            .branches()
            .diff(&source_parent, &picked)
            .unwrap();
        assert!(
            matches!(changes.changes(), [SemanticChange::Field { column, .. }] if column.field().eq_ignore_ascii_case("stamp"))
        );
        drop(source_session);
        let outcome = branches
            .revert_commit(main, before, &merge, CherryPickParent::Mainline(0))
            .unwrap();
        assert!(
            matches!(outcome, PatchOutcome::Applied { .. }),
            "{outcome:?}"
        );
        drop(session);

        let drawing = drawing.reopened();
        let main = drawing.session().branch();
        let session = drawing.session();
        let branches = session.branches();
        let restored = drawing.commit(main);
        let before = RefSpec::Branch(BranchName::new("before-merge").unwrap());
        let removed = branches.diff(&before, &merge).unwrap();
        let restoration = branches.diff(&merge, &restored).unwrap();
        let removed = owners_in(removed.changes(), RecordChange::Removed);
        let added = owners_in(restoration.changes(), RecordChange::Added);
        assert_eq!((removed.len(), added.len()), (3, 3));
        assert!(removed
            .iter()
            .all(|(old, _)| !added.iter().any(|(new, _)| old == new)));
        record_ownership_trace(
            drawing.path.is_some(),
            &removed,
            &added,
            restoration.changes(),
        );
        drawing.assert_tree(main, &["first"]);
    });
}

#[test]
fn a_picked_subtree_joins_the_target_once() {
    Drawing::on_each_medium("pick", |drawing| {
        let main = drawing.session().branch();
        let growing = drawing.cut(main, "growing");
        drawing.cut(growing, "before-pick");
        drawing.add(growing, "incoming");
        let commit = drawing.commit(growing);
        drawing.add(main, "local");

        let drawing = drawing.reopened();
        let main = drawing.session().branch();
        let session = drawing.session().on_branch(drawing.branch("growing"));
        let branches = session.branches();
        let before = branches.observe(main).unwrap().revision();
        let outcome = branches
            .cherry_pick(
                main,
                before,
                &commit,
                CherryPickParent::Single,
                CherryPickOptions::default(),
            )
            .unwrap();
        assert!(
            matches!(outcome, PatchOutcome::Applied { .. }),
            "{outcome:?}"
        );
        drop(session);
        let drawing = drawing.reopened();
        drawing.assert_tree(drawing.session().branch(), &["incoming", "local"]);
    });
}

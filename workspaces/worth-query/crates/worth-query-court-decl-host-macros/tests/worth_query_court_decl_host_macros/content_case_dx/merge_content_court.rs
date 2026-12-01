//! A merge retains content authored on either parent in its own root.
use worth_query_host::facade::branches::{BranchName, MergeOutcome, PreviewOutcome};

use super::{program, CreateSketch, Sketches, SolveInput, Store};

#[test]
fn two_parent_merge_retains_both_payloads_through_reopen() {
    for store in [Store::Memory, Store::Directory] {
        let sketches = Sketches::open(store, "merge-content");
        {
            let session = sketches.session();
            let main = session.branch();
            let branches = session.branches();
            let name = BranchName::new("sketch-draft").unwrap();
            let base = branches.observe(main).unwrap();
            let side = branches
                .create_branch(main, &name, base.revision())
                .unwrap()
                .branch();

            sketches.create(21, b"main outline", SolveInput::Unsolved);
            sketches
                .session()
                .on_branch(side)
                .run(CreateSketch {
                    drawing: program::DRAWING,
                    sketch: 22,
                    outline: b"draft outline".to_vec(),
                    solve: SolveInput::Unsolved,
                })
                .unwrap();

            let PreviewOutcome::Preview(preview) = branches.preview_merge(main, side).unwrap()
            else {
                panic!("the source added a sketch");
            };
            let review = preview.review().expect("the owner can review the merge");
            assert!(matches!(
                branches.merge(main, side, review).unwrap(),
                MergeOutcome::Merged { .. }
            ));
        }

        let sketches = sketches.reopen();
        assert_eq!(sketches.content(21).outline, b"main outline");
        assert_eq!(sketches.content(22).outline, b"draft outline");
    }
}

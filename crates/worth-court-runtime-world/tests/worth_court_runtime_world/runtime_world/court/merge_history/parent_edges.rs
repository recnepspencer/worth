//! Which parent a commit's change is taken against, as a conformance trace for the
//! proved Lean model (`ParentEdge`).
//!
//! With `WORTH_SEMANTIC_GIT_TRACE_DIR=<dir>` the lines are written to
//! `<dir>/parent_edges.ndjson`, which `lake exe conformance` checks.
use std::fmt::Write as _;
use worth_runtime_world::facade::commit_dag::{select_parent, ParentSelectionDenial};
use worth_runtime_world::facade::CommitParentEdge;

#[test]
fn the_parent_a_change_is_taken_against_is_one_the_commit_has() {
    let mut trace = String::new();
    for parents in 0..=2 {
        for named in [None, Some(0), Some(1), Some(2), Some(u8::MAX)] {
            let selected = select_parent(parents, named);
            match (parents, named) {
                (0, _) => assert_eq!(selected, Err(ParentSelectionDenial::RootCommit)),
                (1, None) | (1 | 2, Some(0)) => {
                    assert_eq!(selected, Ok(CommitParentEdge::Mainline));
                }
                (2, None) => assert_eq!(selected, Err(ParentSelectionDenial::ParentNotNamed)),
                (2, Some(1)) => assert_eq!(selected, Ok(CommitParentEdge::MergedSource)),
                (_, Some(index)) => {
                    assert_eq!(selected, Err(ParentSelectionDenial::NoSuchParent { index }));
                }
                _ => unreachable!("no commit has more parents"),
            }
            let spelled = match selected {
                Ok(CommitParentEdge::Mainline) => "mainline".to_owned(),
                Ok(CommitParentEdge::MergedSource) => "merged_source".to_owned(),
                Err(ParentSelectionDenial::RootCommit) => "root_commit".to_owned(),
                Err(ParentSelectionDenial::ParentNotNamed) => "parent_not_named".to_owned(),
                Err(ParentSelectionDenial::NoSuchParent { index }) => {
                    format!("no_such_parent {index}")
                }
            };
            let named = named.map_or("null".to_owned(), |index| index.to_string());
            writeln!(
                trace,
                r#"{{"parents":{parents},"named":{named},"selected":"{spelled}"}}"#
            )
            .unwrap();
        }
    }
    if let Some(dir) = std::env::var_os("WORTH_SEMANTIC_GIT_TRACE_DIR") {
        let path = std::path::Path::new(&dir).join("parent_edges.ndjson");
        std::fs::write(path, trace).unwrap();
    }
}

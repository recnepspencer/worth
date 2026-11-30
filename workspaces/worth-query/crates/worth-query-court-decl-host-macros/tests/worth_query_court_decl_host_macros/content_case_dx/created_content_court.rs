//! A created entity's row and case carry attached content, and the commit
//! publishes the frames with them.
use super::schema::Solve;
use super::sketch::{SketchContent, SolveInput};
use super::{Sketches, Store};

#[test]
fn a_created_sketch_reads_back_its_exact_content_in_memory_and_after_a_directory_reopen() {
    for store in [Store::Memory, Store::Directory] {
        let sketches = Sketches::open(store, "created");
        sketches.create(
            7,
            b"outline-v1",
            SolveInput::Constrained {
                degrees_of_freedom: 0,
                certificate: b"solve-v1".to_vec(),
            },
        );
        let expected = SketchContent {
            outline: b"outline-v1".to_vec(),
            certificate: Some(b"solve-v1".to_vec()),
        };
        assert_eq!(sketches.content(7), expected, "{store:?}");
        let view = sketches.view(7);

        let sketches = sketches.reopen();
        assert_eq!(sketches.content(7), expected, "{store:?} after reopen");
        // The projected references are the frames the view read back.
        assert_eq!(sketches.view(7), view, "{store:?} after reopen");
        assert!(matches!(
            view.solve,
            Solve::Constrained {
                degrees_of_freedom: 0,
                ..
            }
        ));
    }
}

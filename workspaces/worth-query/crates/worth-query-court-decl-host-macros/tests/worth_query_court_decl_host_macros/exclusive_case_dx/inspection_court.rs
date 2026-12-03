//! A program that declares no branch authorization discloses nothing to the
//! inspector, not even to the principal that owns every record.
use std::num::NonZeroUsize;

use worth_query_host::facade::inspect::InspectDenial;

use super::program::LENGTH;
use super::Sketch;

#[test]
fn a_program_without_branch_authorization_refuses_every_inspection() {
    let sketch = Sketch::open();
    let session = sketch.session();
    let limit = NonZeroUsize::new(8).unwrap();
    let refused = Err(InspectDenial::DisclosureDenied);
    for entity in ["Dimension", "Note", "Owner"] {
        assert_eq!(
            session.inspect().entities(entity, None, limit),
            refused,
            "{entity}"
        );
    }
    let key = LENGTH.to_string();
    let hood = session.inspect().neighborhood("Dimension", &key, limit);
    assert_eq!(hood, Err(InspectDenial::DisclosureDenied));
    let snapshot = session.pin_snapshot().expect("the owner pins its branch");
    assert_eq!(
        snapshot.inspect().entities("Dimension", None, limit),
        refused
    );
}

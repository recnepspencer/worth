//! Emergency-elevation records under the dynamic inspector: the principal that
//! reads the whole product is shown them; a principal disclosed them without a
//! reach covering their kind is refused the kind outright.
use std::num::NonZeroUsize;
use std::sync::Arc;

use worth_query_host::facade::inspect::InspectDenial;
use worth_query_host::facade::runtime::time::ControlledTime;

use super::{lifecycle, program, session};

#[test]
fn whole_product_inspection_shows_elevation_records_a_scoped_reader_is_refused() {
    let home = program::open(None, Arc::new(ControlledTime::at_unix_secs(100)));
    let (owner, reviewer) = (session(&home, "alice"), session(&home, "bob"));
    let _approved = lifecycle::approve(&home, &owner, &reviewer);
    let limit = NonZeroUsize::new(64).unwrap();

    let shown = owner.inspect().entities("CapabilityElevation", None, limit);
    let shown = shown.expect("the whole-product reader is shown elevations");
    assert!(!shown.rows.is_empty(), "the approved elevation is shown");
    let key = &shown.rows[0].key;

    let scoped = reviewer.inspect();
    let refused = scoped.entities("CapabilityElevation", None, limit);
    assert_eq!(refused, Err(InspectDenial::DisclosureDenied));
    let hood = scoped.neighborhood("CapabilityElevation", key, limit);
    assert_eq!(hood, Err(InspectDenial::Unavailable));
}

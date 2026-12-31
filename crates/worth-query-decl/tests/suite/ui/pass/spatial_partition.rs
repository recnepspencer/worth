use worth_query_decl::{lowering::IndexKind, SpatialBox, WorthIndex, WorthEntity};
use worth_query_decl::lowering::{WorthIndex, WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "map.room")]
pub struct Room {
    area: SpatialBox<3>,
    floor: u64,
}

#[derive(WorthIndex)]
#[worth(name = "map.rooms", on = Room, spatial(floor; area))]
pub struct Rooms;

// The roles come from the declaration even when storage order is reversed.
fn main() {
    assert_eq!(
        Rooms::INDEX.kind(),
        IndexKind::Spatial {
            field: 0,
            partition: Some(1)
        }
    );
}

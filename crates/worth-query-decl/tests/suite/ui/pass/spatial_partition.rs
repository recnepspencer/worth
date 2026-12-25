use worth_query_decl::{IndexKind, SpatialBox, WorthIndex, WorthMultikeyIndex, WorthSchema};

#[derive(WorthSchema)]
#[worth(entity = "map.room")]
pub struct Room {
    area: SpatialBox<3>,
    floor: u64,
}

#[derive(WorthMultikeyIndex)]
#[worth(index = "map.rooms", on = Room, spatial(floor; area))]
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

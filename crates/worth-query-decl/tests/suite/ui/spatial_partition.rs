use worth_query_decl::{SpatialBox, WorthMultikeyIndex, WorthSchema};

#[derive(WorthSchema)]
#[worth(entity = "map.room")]
pub struct Room {
    area: SpatialBox<3>,
    floor: u64,
}

#[derive(WorthMultikeyIndex)]
#[worth(index = "map.bad_partition", on = Room, spatial(area; area))]
pub struct BadPartition;

#[derive(WorthMultikeyIndex)]
#[worth(index = "map.bad_area", on = Room, spatial(floor; floor))]
pub struct BadArea;

fn main() {}

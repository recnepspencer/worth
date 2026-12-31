use worth_query_decl::{SpatialBox, WorthIndex, WorthEntity};
use worth_query_decl::lowering::{WorthIndex, WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "map.room")]
pub struct Room {
    area: SpatialBox<3>,
    floor: u64,
}

#[derive(WorthIndex)]
#[worth(name = "map.bad_partition", on = Room, spatial(area; area))]
pub struct BadPartition;

#[derive(WorthIndex)]
#[worth(name = "map.bad_area", on = Room, spatial(floor; floor))]
pub struct BadArea;

fn main() {}

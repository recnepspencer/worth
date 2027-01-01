use worth_query_decl::{WorthEntity};
use worth_query_decl::lowering::{PageSpec, WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "map.room")]
pub struct Room {
    area: u64,
}

#[worth_query_decl::listing(name = "map.rooms", from = Room, public)]
pub struct Rooms {
    #[worth(on = Room::AREA, overlaps)]
    window: u64,
}

fn main() {}

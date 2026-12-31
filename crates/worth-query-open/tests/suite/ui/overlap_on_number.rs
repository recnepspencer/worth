use worth_query_decl::{WorthQuery, WorthEntity};
use worth_query_decl::lowering::{WorthQuery, WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "map.room")]
pub struct Room {
    area: u64,
}

#[derive(WorthQuery)]
#[worth(name = "map.rooms", from = Room, public)]
pub struct Rooms {
    #[worth(on = Room::AREA, overlaps)]
    window: u64,
}

fn main() {}

use worth_query_decl::{WorthQuery, WorthSchema};

#[derive(WorthSchema)]
#[worth(entity = "map.room")]
pub struct Room {
    area: u64,
}

#[derive(WorthQuery)]
#[worth(query = "map.rooms", from = Room, public)]
pub struct Rooms {
    #[worth(on = Room::AREA, overlaps)]
    window: u64,
}

fn main() {}

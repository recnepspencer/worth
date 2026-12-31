//! `written_by` and `initial` are refused at derive time on records, home
//! entities, and action input fields.

use worth_query_decl::{WorthAction, WorthEntity, WorthRecord};

#[derive(WorthRecord)]
#[worth(name = "bad.rec", key(id))]
pub struct BadRecord {
    pub id: u64,
    #[worth(written_by(Edit), initial = 0)]
    pub state: u64,
}

#[derive(WorthEntity)]
#[worth(name = "bad.home", scope = home)]
pub struct BadHome {
    #[worth(written_by(Edit), initial = 0)]
    pub state: u64,
}

#[derive(WorthEntity)]
#[worth(name = "bad.item")]
pub struct Item {
    pub v: u64,
}

#[derive(WorthAction)]
#[worth(name = "bad.edit", writes(Item))]
pub struct Edit {
    #[worth(written_by(Edit), initial = 0)]
    pub arg: u64,
}

fn main() {}

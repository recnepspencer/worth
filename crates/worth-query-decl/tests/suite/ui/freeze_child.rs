use worth_query_decl::{WorthBinaryValue, WorthSchema};

#[derive(WorthBinaryValue)]
#[worth(namespace = "freeze.state")]
#[repr(u8)]
pub enum State {
    Draft = 1,
    Released = 2,
}

#[derive(WorthSchema)]
#[worth(entity = "freeze.item", frozen_when(STATE = State::Released))]
pub struct Item {
    pub state: State,
}

#[derive(WorthSchema)]
#[worth(entity = "freeze.note", disclosed_with = Item, frozen_when(STATE = State::Released))]
pub struct Note {
    pub item: worth_query_decl::EntityRef<Item>,
    pub state: State,
}

fn main() {}

use worth_query_decl::{WorthBinaryValue, WorthEntity};
use worth_query_decl::lowering::{WorthEntity};

#[derive(WorthBinaryValue)]
#[worth(name = "freeze.state")]
#[repr(u8)]
pub enum State {
    Draft = 1,
    Released = 2,
}

#[derive(WorthEntity)]
#[worth(name = "freeze.item", frozen_when(STATE = State::Released))]
pub struct Item {
    pub state: State,
}

#[derive(WorthEntity)]
#[worth(name = "freeze.note", disclosed_with = Item, frozen_when(STATE = State::Released))]
pub struct Note {
    pub item: worth_query_decl::EntityRef<Item>,
    pub state: State,
}

fn main() {}

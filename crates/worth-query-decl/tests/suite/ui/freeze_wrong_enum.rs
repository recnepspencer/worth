use worth_query_decl::{WorthBinaryValue, WorthEntity};
use worth_query_decl::lowering::{WorthEntity};

#[derive(WorthBinaryValue)]
#[worth(name = "freeze.state")]
#[repr(u8)]
pub enum State {
    Draft = 1,
    Released = 2,
}

#[derive(WorthBinaryValue)]
#[worth(name = "freeze.other")]
#[repr(u8)]
pub enum Other {
    Draft = 1,
    Released = 2,
}

#[derive(WorthEntity)]
#[worth(name = "freeze.item", frozen_when(STATE = Other::Released))]
pub struct Item {
    pub state: State,
}

fn main() {}

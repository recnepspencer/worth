use worth_query_decl::{WorthBinaryValue, WorthSchema};

#[derive(WorthBinaryValue)]
#[worth(namespace = "freeze.state")]
#[repr(u8)]
pub enum State {
    Draft = 1,
    Released = 2,
}

#[derive(WorthBinaryValue)]
#[worth(namespace = "freeze.other")]
#[repr(u8)]
pub enum Other {
    Draft = 1,
    Released = 2,
}

#[derive(WorthSchema)]
#[worth(entity = "freeze.item", frozen_when(STATE = Other::Released))]
pub struct Item {
    pub state: State,
}

fn main() {}

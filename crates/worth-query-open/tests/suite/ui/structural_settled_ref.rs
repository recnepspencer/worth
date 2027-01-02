use worth_query_decl::lowering::SettledRef;
use worth_query_decl::{EntityRef, WorthEntity, WorthSettledRow};

#[derive(WorthEntity)]
#[worth(name = "shop.part", structural)]
pub struct Part {
    pub position: u64,
}

#[derive(WorthSettledRow)]
#[worth(name = "shop.contact", key(left, right), witnessed_by(left, right))]
pub struct Contact {
    pub left: EntityRef<Part>,
    pub right: EntityRef<Part>,
    pub gap: u64,
}

#[derive(WorthEntity)]
#[worth(name = "shop.note", structural)]
pub struct Note {
    pub contact: SettledRef<Contact>,
}

fn main() {}

#[path = "../compile_fences/addresses.rs"]
mod addresses;
use addresses::*;
use worth_query_decl::{EntityRef, FollowRef, WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "address.selection", disclosed_with = Book)]
pub struct Selection {
    pub book: EntityRef<Book>,
    #[worth(follows)]
    pub target: FollowRef<Book>,
    #[worth(follows)]
    pub optional: Option<FollowRef<Book>>,
}

fn main() {}

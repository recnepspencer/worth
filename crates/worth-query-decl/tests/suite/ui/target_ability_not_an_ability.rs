use worth_query_decl::{BoundedString, WorthEntity};
use worth_query_decl::lowering::{WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "fence.order")]
pub struct Order {
    pub title: BoundedString<8>,
}

#[derive(WorthEntity)]
#[worth(name = "fence.part")]
pub struct Part {
    pub name: BoundedString<8>,
}

// Linking needs an ability the program grants; there is no built-in
// `Relate`, so a domain ability (`#[derive(WorthAbilities)]`) names it.
#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "fence.uses", from = Order, to = Part, target_ability = Relate)]
pub struct Uses;

fn main() {}

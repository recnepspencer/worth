use worth_query_decl::{BoundedString, WorthSchema};

#[derive(WorthSchema)]
#[worth(entity = "fence.order")]
pub struct Order {
    pub title: BoundedString<8>,
}

#[derive(WorthSchema)]
#[worth(entity = "fence.part")]
pub struct Part {
    pub name: BoundedString<8>,
}

// Linking needs an ability the program grants; there is no built-in
// `Relate`, so a domain ability (`#[derive(WorthAbilities)]`) names it.
#[derive(WorthSchema)]
#[worth(relation = "fence.uses", from = Order, to = Part, target_ability = Relate)]
pub struct Uses;

fn main() {}

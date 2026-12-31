use worth_query_decl::{worth_program, WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "acme.order")]
pub struct Order {
    pub quantity: u32,
}

worth_program! {
    pub struct Shop;
    name: "acme.shop",
    entities: [Order],
}

fn main() {}

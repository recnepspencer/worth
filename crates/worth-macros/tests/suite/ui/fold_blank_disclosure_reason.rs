#[derive(worth_macros::WorthFold)]
#[worth(name = "stock.mass", along = Line, node(Item::GRAMS), summary = Grams, releases = "  ")]
pub struct Mass;

fn main() {}

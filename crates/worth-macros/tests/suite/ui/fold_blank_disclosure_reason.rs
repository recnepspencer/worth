#[derive(worth_macros::WorthFold)]
#[worth(fold = "stock.mass", along = Line, node(Item::GRAMS), summary = Grams, releases = "  ")]
pub struct Mass;

fn main() {}

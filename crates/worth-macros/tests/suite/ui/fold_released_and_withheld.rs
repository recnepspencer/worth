#[derive(worth_macros::WorthFold)]
#[worth(name = "stock.mass", along = Line, node(Item::GRAMS), summary = Grams, releases = "carriers", withheld_targets = "partial")]
pub struct Mass;

fn main() {}

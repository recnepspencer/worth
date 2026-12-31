use worth_query_decl::{Label, WorthKey};
use worth_query_decl::lowering::{WorthKey};
#[derive(Clone, Eq, Ord, PartialEq, PartialOrd, WorthKey)]
#[worth(name = "stock.key", version = 1, life = owner)]
pub struct Key(pub Label<32>);

fn main() {}

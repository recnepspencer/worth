use worth_query_decl::{Label, WorthEntity};
use worth_query_decl::lowering::{WorthEntity};
#[derive(WorthEntity)]
#[worth(name = "stock.list", structural)]
pub struct List { pub title: Label<32> }
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "stock.read", question = worth_query_decl::EntityRef<List>, output = u64, labels(List::TITLE), targets(List), reads(List::TITLE))]
pub struct Read;

fn main() {}

use worth_query_decl::{Label, WorthEntity};
use worth_query_decl::lowering::{WorthEntity};
#[derive(WorthEntity)]
#[worth(name = "stock.list", structural)]
pub struct List { pub title: Label<32> }
#[path = "../compile_fences/addresses.rs"]
mod addresses;
#[derive(worth_query_decl::WorthProducer)]
#[worth(name = "stock.read", subject = List, output = u64, labels(List::TITLE), emits(addresses::Page))]
pub struct Read;

fn main() {}

use worth_query_decl::{Label, WorthSchema};
#[derive(WorthSchema)]
#[worth(entity = "stock.list", structural)]
pub struct List { pub title: Label<32> }
#[path = "../compile_fences/addresses.rs"]
mod addresses;
#[derive(worth_query_decl::WorthProducer)]
#[worth(producer = "stock.read", evaluation = fresh, output = u64, required,
        reads(List), labels(List::TITLE), emits(addresses::Page))]
pub struct Read;

fn main() {}

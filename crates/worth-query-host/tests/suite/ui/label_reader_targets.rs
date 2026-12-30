use worth_query_decl::{Label, WorthSchema};
#[derive(WorthSchema)]
#[worth(entity = "stock.list", structural)]
pub struct List { pub title: Label<32> }
#[derive(worth_query_decl::WorthProducer)]
#[worth(producer = "stock.read", evaluation = fresh, output = u64,
        reads(List), labels(List::TITLE), targets(List))]
pub struct Read;

fn main() {}

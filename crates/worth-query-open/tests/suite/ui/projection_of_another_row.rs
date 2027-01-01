use worth_query_decl::{EntityRef, WorthEntity};
use worth_query_decl::lowering::{Declares, Entity, RowSelection, WorthEntity};
use worth_query_host::{Reads, Error};
use worth_query_ops::OpsReadExt;

#[derive(WorthEntity)]
#[worth(name = "stock.item")]
pub struct Item { pub sku: u64 }

#[derive(WorthEntity)]
#[worth(name = "stock.order")]
pub struct Order { pub sku: u64 }

#[worth_query_decl::view(of = Item)]
pub struct Code { pub sku: u64 }

fn project<P: Declares<Entity, Item>, W>(r: &Reads<'_, P, W>, order: EntityRef<Order>) -> Result<Code, Error> {
    r.project::<Code>(order)
}

fn main() {}

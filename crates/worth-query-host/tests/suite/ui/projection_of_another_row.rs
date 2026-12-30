use worth_query_decl::{Declares, Entity, EntityRef, WorthProjection, WorthSchema};
use worth_query_host::{Confined, Error};

#[derive(WorthSchema)]
#[worth(entity = "stock.item")]
pub struct Item { pub sku: u64 }

#[derive(WorthSchema)]
#[worth(entity = "stock.order")]
pub struct Order { pub sku: u64 }

#[derive(WorthProjection)]
#[worth(of = Item)]
pub struct Code { pub sku: u64 }

fn project<P: Declares<Entity, Item>, W>(r: &Confined<'_, P, W>, order: EntityRef<Order>) -> Result<Code, Error> {
    r.project::<Code>(order)
}

fn main() {}

use worth_query_decl::{Declares, Entity, EntityRef, WorthSchema};
use worth_query_host::{Error, FieldRevision, PinnedSnapshot};

#[derive(WorthSchema)]
#[worth(entity = "history.item")]
pub struct Item { pub amount: i64 }

#[derive(WorthSchema)]
#[worth(entity = "history.other")]
pub struct Other { pub amount: i64 }

fn lawful<P: Declares<Entity, Item>>(pin: &PinnedSnapshot<P>, row: EntityRef<Item>) -> Result<Vec<FieldRevision<i64>>, Error> {
    pin.why_changed(row, Item::AMOUNT, 1)
}

fn wrong<P: Declares<Entity, Item>>(pin: &PinnedSnapshot<P>, row: EntityRef<Item>) -> Result<Vec<FieldRevision<i64>>, Error> {
    pin.why_changed(row, Other::AMOUNT, 1)
}

fn main() {}

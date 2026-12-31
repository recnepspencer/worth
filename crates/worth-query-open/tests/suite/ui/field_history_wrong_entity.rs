use worth_query_decl::{EntityRef, WorthEntity};
use worth_query_decl::lowering::{Declares, Entity, WorthEntity};
use worth_query_host::{Error, PinnedSnapshot};
use worth_query_ops::{FieldRevision, PinnedSnapshotOpsExt};

#[derive(WorthEntity)]
#[worth(name = "history.item")]
pub struct Item { pub amount: i64 }

#[derive(WorthEntity)]
#[worth(name = "history.other")]
pub struct Other { pub amount: i64 }

fn lawful<P: Declares<Entity, Item>>(pin: &PinnedSnapshot<P>, row: EntityRef<Item>) -> Result<Vec<FieldRevision<i64>>, Error> {
    pin.why_changed(row, Item::AMOUNT, 1)
}

fn wrong<P: Declares<Entity, Item>>(pin: &PinnedSnapshot<P>, row: EntityRef<Item>) -> Result<Vec<FieldRevision<i64>>, Error> {
    pin.why_changed(row, Other::AMOUNT, 1)
}

fn main() {}

use worth_query_decl::{BlobField, WorthBinaryValue, WorthEntity};
use worth_query_decl::lowering::{WorthEntity};
trait Storage { type Column; }
#[derive(WorthBinaryValue)]
#[worth(name = "stock.note")]
pub struct Note(pub u32);
impl Storage for Note { type Column = BlobField<Note>; }
type Stored<T> = <T as Storage>::Column;
#[derive(WorthEntity)]
#[worth(name = "stock.list", structural)]
pub struct List {
    pub note: Option<Stored<Note>>,
}

fn main() {}

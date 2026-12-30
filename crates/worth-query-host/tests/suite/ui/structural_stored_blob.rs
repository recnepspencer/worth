use worth_query_decl::{BlobField, WorthBinaryValue, WorthSchema};
trait Storage { type Column; }
#[derive(WorthBinaryValue)]
#[worth(namespace = "stock.note")]
pub struct Note(pub u32);
impl Storage for Note { type Column = BlobField<Note>; }
type Stored<T> = <T as Storage>::Column;
#[derive(WorthSchema)]
#[worth(entity = "stock.list", structural)]
pub struct List {
    pub note: Option<Stored<Note>>,
}

fn main() {}

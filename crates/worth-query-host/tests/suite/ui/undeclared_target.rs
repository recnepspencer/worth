#[path = "../compile_fences/addresses.rs"]
mod addresses;
use addresses::*;
use worth_query_decl::WorthProducer;

#[derive(WorthProducer)]
#[worth(producer="address.only_notes", evaluation=fresh,output=u64,reads(Book),required,emits(Note))]
pub struct OnlyNotes;

fn wrong(rows: &worth_query_host::RowSet<OnlyNotes>, number: Number) {
    let _ = rows.target::<Page>(number);
}

fn main() {}

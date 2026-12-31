#[path = "../compile_fences/addresses.rs"]
mod addresses;
use addresses::*;

fn wrong(rows:&mut worth_query_open::RowSet<Publish>,number:Number,id:worth_query_decl::EntityRef<Page>) {
    let _=rows.put(number,NewPage{next:id});
}

fn main() {}

#[path = "../compile_fences/addresses.rs"]
mod addresses;
use addresses::*;

#[derive(worth_query_decl::WorthProducer)]
#[worth(name="address.bad", subject = Book, output=u64, emits(Page,Next))]
pub struct Bad;

fn wrong(rows:&mut worth_query_open::RowSet<Bad>, page:worth_query_decl::lowering::Slot<Page>) {
    let _=rows.link::<Next>(page.clone().into(),page.into());
}

fn main() {}

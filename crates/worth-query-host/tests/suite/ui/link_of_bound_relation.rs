#[path = "../compile_fences/addresses.rs"]
mod addresses;
use addresses::*;

#[derive(worth_query_decl::WorthProducer)]
#[worth(producer="address.bad", evaluation=fresh,output=u64,reads(Book),required,emits(Page,Next))]
pub struct Bad;

fn wrong(rows:&mut worth_query_host::RowSet<Bad>, page:worth_query_decl::Slot<Page>) {
    let _=rows.link::<Next>(page.clone().into(),page.into());
}

fn main() {}

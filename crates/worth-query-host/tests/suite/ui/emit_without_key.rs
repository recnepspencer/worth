#[path = "../compile_fences/addresses.rs"]
mod addresses;
use addresses::*;

#[derive(worth_query_decl::WorthProducer)]
#[worth(producer="address.bad", subject = Book, output=u64, emits(Book))]
pub struct Bad;

fn main() {}

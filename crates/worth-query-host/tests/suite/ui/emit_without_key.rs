#[path = "../compile_fences/addresses.rs"]
mod addresses;
use addresses::*;

#[derive(worth_query_decl::WorthProducer)]
#[worth(producer="address.bad", evaluation=fresh,output=u64,reads(Book),required,emits(Book))]
pub struct Bad;

fn main() {}

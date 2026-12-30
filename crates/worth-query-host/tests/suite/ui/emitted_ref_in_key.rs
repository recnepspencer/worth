#[path = "../compile_fences/addresses.rs"]
mod addresses;
use addresses::*;

#[derive(Clone,Eq,Ord,PartialEq,PartialOrd,worth_query_decl::WorthKey)]
#[worth(key="address.bad",version=1,life=owner)]
pub struct Bad(pub worth_query_decl::EntityRef<Page>);

fn main() {}

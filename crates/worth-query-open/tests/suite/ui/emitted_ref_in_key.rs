#[path = "../compile_fences/addresses.rs"]
mod addresses;
use addresses::*;

#[derive(Clone,Eq,Ord,PartialEq,PartialOrd,worth_query_decl::WorthKey)]
#[worth(name="address.bad",version=1,life=owner)]
pub struct Bad(pub worth_query_decl::EntityRef<Page>);

#[derive(Clone,Eq,Ord,PartialEq,PartialOrd,worth_query_decl::WorthKey)]
#[worth(name="address.bad_chain",version=1,life=owner)]
pub struct BadChain(pub worth_query_decl::BoundedVec<worth_query_decl::EntityRef<Page>,3>);

fn main() {}

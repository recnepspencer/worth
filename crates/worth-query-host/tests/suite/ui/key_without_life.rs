#[derive(Clone,Eq,Ord,PartialEq,PartialOrd,worth_query_decl::WorthKey)]
#[worth(name="address.bad",version=1)]
pub struct Bad(pub u64);

fn main() {}

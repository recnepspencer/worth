use worth_query_decl::{EntityRef, WorthKey};
use worth_query_decl::lowering::{PersistentNameId, WorthKey};

#[derive(Clone, Eq, Ord, PartialEq, PartialOrd, WorthKey)]
#[worth(name = "pick.bad", version = 1)]
pub struct Bad(EntityRef<pick_parts::Part>, PersistentNameId);

fn main() {}

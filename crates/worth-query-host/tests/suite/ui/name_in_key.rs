use worth_query_decl::{EntityRef, PersistentNameId, WorthKey};
#[path = "../compile_fences/names.rs"]
mod names;

#[derive(Clone, Eq, Ord, PartialEq, PartialOrd, WorthKey)]
#[worth(key = "pick.bad", version = 1)]
pub struct Bad(EntityRef<names::Part>, PersistentNameId);

fn main() {}

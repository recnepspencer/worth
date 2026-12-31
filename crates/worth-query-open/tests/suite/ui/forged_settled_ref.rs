use worth_query_decl::{EntityId};
use worth_query_decl::lowering::{SettledRef, WorthSettledRow};

fn from_bare_id<R: WorthSettledRow>(id: EntityId) -> SettledRef<R> {
    SettledRef::new(id)
}

fn main() {}

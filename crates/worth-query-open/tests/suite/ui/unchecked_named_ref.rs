use pick_parts::*;
use worth_query_decl::*;
use worth_query_decl::lowering::*;

fn main() {
    let _ = NamedRef::<Names>::new(PersistentNameId::from_bytes([0; 32]));
}

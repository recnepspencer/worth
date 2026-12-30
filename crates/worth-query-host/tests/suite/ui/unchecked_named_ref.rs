#[path = "../compile_fences/names.rs"]
mod names;
use names::*;
use worth_query_decl::*;

fn main() {
    let _ = NamedRef::<Names>::new(PersistentNameId::from_bytes([0; 32]));
}

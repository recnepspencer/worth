#[path = "../compile_fences/addresses.rs"]
mod addresses;
use addresses::*;

fn wrong(draft:&mut worth_query_host::Draft<Books,Edit>,page:worth_query_decl::EntityRef<Page>) {
    let _=draft.relate::<Next>(page,page);
}

fn main() {}

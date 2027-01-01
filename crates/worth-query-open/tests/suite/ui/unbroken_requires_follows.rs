#[path = "../compile_fences/addresses.rs"]
mod addresses;
use addresses::*;
use worth_query_decl::EntityRef;
use worth_query_host::Draft;

fn wrong(draft: &mut Draft<Books, Edit>, book: EntityRef<Book>) {
    let _ = draft.unbroken(Page::NEXT, book);
}

fn main() {}

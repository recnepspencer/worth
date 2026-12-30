#[path = "../compile_fences/declared.rs"]
mod declared;
use declared::*;
use worth_query_decl::EntityRef;
use worth_query_host::Confined;

/// A recipe asks only what its declaration uses.
fn asks(c: &Confined<'_, Jobs, Price>, board: EntityRef<Board>) {
    let _ = c.ask::<Bill>(&board);
    let _ = c.ask_each::<Bill>(&[board]);
}

fn main() {}

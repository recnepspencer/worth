#[path = "../compile_fences/declared.rs"]
mod declared;
use declared::*;
use worth_query_decl::EntityRef;
use worth_query_host::ProducerReads;

/// `Cost` declares `reads(Task::COST)` alone. Another field of that row is
/// undeclared, and so are its presence through another row, its formula
/// result and its released projection.
fn wrong(reads: &mut ProducerReads<'_, Cost>, task: EntityRef<Task>, board: EntityRef<Board>) {
    let _ = reads.read_field(task, Task::POSITION);
    let _ = reads.exists(board);
    let _ = reads.formula_value(task, Task::RULE);
    let _ = reads.linked_field::<Next, _, _>(task, Task::COST);
}

fn main() {}

#[path = "../compile_fences/declared.rs"]
mod declared;
use declared::*;
use worth_query_decl::EntityRef;
use worth_query_open::{ProducerReads, ProducerStop};

/// A helper is held to its own set, whatever its caller declares.
fn helper(reads: &mut ProducerReads<'_, Position>, task: EntityRef<Task>) -> Result<i64, ProducerStop> {
    reads.read_field(task, Task::COST)
}

/// `Claims` includes `Position` and `Cost` does not.
fn caller(
    claims: &mut ProducerReads<'_, Claims>,
    cost: &mut ProducerReads<'_, Cost>,
    task: EntityRef<Task>,
) {
    let _ = position(&mut claims.scoped(), task);
    let _ = position(&mut cost.scoped(), task);
    let _ = position(claims, task);
}

fn main() {}

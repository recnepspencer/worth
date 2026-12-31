#[path = "../compile_fences/declared.rs"]
mod declared;
use declared::*;
use worth_query_decl::{EntityRef};
use worth_query_decl::lowering::{NoRefusal};
use worth_query_host::{Confined, Demanded, SnapshotRead, Work};

/// A recipe's reads are recorded on its own thread. Its workers are asked
/// through `ask_each`.
fn reads(c: &Confined<'_, Jobs, Bill>, work: &Work, tasks: &[EntityRef<Task>]) {
    let _ = work.map_ordered(tasks, |_, task| {
        c.field(*task, Task::COST)?;
        Ok::<_, Demanded<NoRefusal>>(())
    });
}

fn main() {}

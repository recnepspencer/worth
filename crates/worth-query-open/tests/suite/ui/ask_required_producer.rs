#[path = "../compile_fences/declared.rs"]
mod declared;
use declared::*;
use worth_query_decl::EntityRef;
use worth_query_host::Reads;
use worth_query_ops::JobContext;

/// What a commit settles is read from its row, never asked.
fn asks(job: &JobContext<'_, Jobs>, c: &Reads<'_, Jobs, Bill>, task: EntityRef<Task>) {
    let _ = job.ask::<Cost>(&task);
    let _ = c.ask::<Cost>(&task);
}

fn main() {}

#[path = "../compile_fences/declared.rs"]
mod declared;
use declared::*;
use worth_query_decl::EntityRef;
use worth_query_host::Confined;
use worth_query_ops::JobContext;

fn asks(job: &JobContext<'_, Jobs>, c: &Confined<'_, Jobs, Bill>, board: EntityRef<Board>) {
    let _ = job.ask::<Price>(&board);
    let _ = c.ask_each::<Price>(&[board]);
}

fn main() {}

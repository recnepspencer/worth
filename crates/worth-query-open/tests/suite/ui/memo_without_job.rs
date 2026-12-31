#[path = "../compile_fences/declared.rs"]
mod declared;
use declared::*;
use worth_query_decl::EntityRef;
use worth_query_host::{Home, PinnedSnapshot};
use worth_query_ops::{JobContext, OpsHome};

/// Saving needs a job. Callers cannot supply recipe code.
fn asks(home: &Home<Jobs>, pin: &PinnedSnapshot<Jobs>, job: &JobContext<'_, Jobs>, task: EntityRef<Task>) {
    let _ = home.ask::<Price>(&task);
    let _ = OpsHome::new(home).memo_writer().persist_answer::<Price>(pin, &task);
    let _ = job.ask::<Price>(&task, |_, _| Ok(1));
}

fn main() {}

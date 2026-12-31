#[path = "../compile_fences/declared.rs"]
mod declared;
use declared::*;
use worth_query_decl::{EntityRef, WorthProducer};
use worth_query_host::{OrderedProbe, ProducerReads};

#[derive(WorthProducer)]
#[worth(name = "tasks.running", subject = Task, rank = Task::POSITION, owner = Task::BOARD,
    reads_earlier(Task::COST), uses_earlier(Cost), probes_earlier(ByCost), output = u64)]
pub struct Running;

/// A strict prefix never becomes a read of the current rank.
fn wrong(
    reads: &mut ProducerReads<'_, Running>,
    (task, board): (EntityRef<Task>, EntityRef<Board>),
    probe: OrderedProbe<i64>,
) {
    let _ = reads.read_field(task, Task::COST);
    let _ = reads.exists(task);
    let _ = reads.output::<Cost>(task);
    let _ = reads.probe::<ByCost>(board, probe);
}

fn main() {}

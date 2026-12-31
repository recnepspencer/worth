#[path = "../compile_fences/declared.rs"]
mod declared;
use declared::*;
use worth_query_decl::{EntityRef, WorthProducer};
use worth_query_host::{OrderedProbe, ProducerReads};

#[derive(WorthProducer)]
#[worth(name = "tasks.settled", subject = Task, rank = Task::POSITION, owner = Task::BOARD,
    reads(Task::COST), uses(Cost), probes(ByCost), output = u64)]
pub struct Current;

fn wrong(
    reads: &mut ProducerReads<'_, Current>,
    (task, board): (EntityRef<Task>, EntityRef<Board>),
    probe: OrderedProbe<i64>,
) {
    let _ = reads.earlier().read_field(task, Task::COST);
    let _ = reads.earlier().exists(task);
    let _ = reads.earlier().output::<Cost>(task);
    let _ = reads.earlier().probe::<ByCost>(board, probe);
}

/// Only a ranked producer has earlier ranks.
fn unranked(reads: &mut ProducerReads<'_, Cost>) {
    let _ = reads.earlier();
    let _ = reads.rank();
}

fn main() {}

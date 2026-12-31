use worth_query_decl::{EntityId, WorthProgram};
use worth_query_host::MAIN;
use worth_query_open::ReadReplica;

fn writer<P: WorthProgram>(replica: ReadReplica<P>, who: EntityId) {
    replica.session(who);
    replica.due_effects(1);
    replica.tick_schedules(MAIN);
    replica.governance();
    replica.promote();
    replica.reclaim_pages();
    replica.reveal();
    replica.checkpoint();
}
fn main() {}

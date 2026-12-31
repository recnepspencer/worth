use worth_query_decl::{WorthProgram, EntityId};
use worth_query_host::{ReadReplica, MAIN};

fn writer<P: WorthProgram>(replica: ReadReplica<P>, who: EntityId) {
    replica.session(who);
    replica.effects();
    replica.tick_schedules(MAIN);
    replica.governance();
    replica.promote();
    replica.storage();
    replica.secrets();
    replica.checkpoint();
}
fn main() {}

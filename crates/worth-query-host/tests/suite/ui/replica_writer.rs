use worth_query_decl::WorthProgram;
use worth_query_host::{PrincipalId, ReadReplica, MAIN};

fn writer<P: WorthProgram>(replica: ReadReplica<P>, who: PrincipalId) {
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

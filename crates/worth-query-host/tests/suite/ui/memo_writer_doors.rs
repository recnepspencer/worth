use worth_query_decl::EntityId;
use worth_query_host::MemoWriter;

fn doors<P>(writer: &MemoWriter<P>, who: EntityId) {
    let _ = writer.session(who);
    let _ = writer.ref_transaction();
    let _ = writer.branches();
    let _ = writer.governance();
}

fn main() {}

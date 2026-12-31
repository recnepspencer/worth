use worth_query_decl::EntityId;
use worth_query_host::{Conflict, ConflictSeal, Side};

fn forge(entity: EntityId, seal: ConflictSeal) {
    let _ = ConflictSeal {};
    let _ = Conflict::Delete {
        entity,
        edited_side: Side::Source,
        seal,
    };
}

fn main() {}

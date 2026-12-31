use worth_query_decl::EntityId;
use worth_query_host::{ConflictKind, FieldConflict, LifecycleConflict};

fn forge(entity: EntityId) {
    let _ = FieldConflict {
        entity,
        row: "part",
        field: "cost",
        kind: ConflictKind::BothModified,
    };
    let _ = LifecycleConflict { entity };
}

fn main() {}

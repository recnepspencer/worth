use worth_query_host::{ConflictKind, EntityId, FieldConflict, LifecycleConflict};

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

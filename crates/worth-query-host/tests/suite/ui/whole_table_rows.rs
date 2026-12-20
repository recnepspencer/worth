use worth_query_host::{EntityId, Reading};

fn main() {
    let rows: [EntityId; 0] = [];
    let _renamed = Reading::of(b"recipe");
    let _narrowed = Reading::whole_tables(b"recipe").rows(&rows);
}

use worth_relational::Home;
use worth_store::Durability;

fn bypass(home: &Home) {
    let _ = home.store().commit(b"outside the writer", Durability::StrictFullSync, ());
    let _ = home.archive_control().commit(b"outside the writer", Durability::StrictFullSync, ());
    let _ = home.archive_control().store;
    let _: &worth_store::Store = &home.archive_control();
}

fn main() {}

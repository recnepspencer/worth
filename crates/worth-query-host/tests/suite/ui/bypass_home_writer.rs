use worth_relational::Home;
use worth_store::Durability;

fn bypass(home: &Home) {
    let _ = home.store().commit(b"outside the writer", Durability::StrictFullSync, ());
}

fn main() {}

#[path = "../compile_fences/checks.rs"]
mod checks;
use checks::{Bins, Carton, Weight as Exposure};
use worth_query_decl::EntityRef;
use worth_query_host::{ReadHead};

fn read(pin: &ReadHead<Bins>, other: EntityRef<Carton>) {
    let _ = pin.output::<Exposure>(other);
}

fn main() {}

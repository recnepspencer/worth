#![deny(unused_must_use)]
include!("../compile_fences/reach.rs");

fn refused(p: &PinnedSnapshot<Picks>, a: EntityRef<Task>, b: EntityRef<Order>) {
    let _ = p.reaches::<Path>(a, b);
}
fn main() {}

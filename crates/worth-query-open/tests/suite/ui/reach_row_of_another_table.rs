#![deny(unused_must_use)]
include!("../compile_fences/reach.rs");

fn refused(p: &ReadHead<Picks>, a: EntityRef<Task>, b: EntityRef<Order>) {
    let _ = p.reaches::<Path>(a, b);
}
fn main() {}

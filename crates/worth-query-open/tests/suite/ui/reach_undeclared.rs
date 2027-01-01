#![deny(unused_must_use)]
include!("../compile_fences/reach.rs");

fn refused(p: &ReadHead<Picks>, a: EntityRef<Task>, b: EntityRef<Task>) {
    let _ = p.reaches::<Other>(a, b);
}
fn main() {}

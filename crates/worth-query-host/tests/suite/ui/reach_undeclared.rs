#![deny(unused_must_use)]
include!("../compile_fences/reach.rs");

fn refused(p: &PinnedSnapshot<Picks>, a: EntityRef<Task>, b: EntityRef<Task>) {
    let _ = p.reaches::<Other>(a, b);
}
fn main() {}

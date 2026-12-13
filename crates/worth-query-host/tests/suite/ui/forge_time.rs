use worth_relational::Error;
use worth_value::Timestamp;

// Even the parent of the clock module cannot manufacture a sample.
#[path = "../../../../worth-relational/src/home/clock.rs"]
mod clock;

fn main() {
    let wall = Timestamp::from_unix_micros(10);
    let _ = clock::Accepted(wall);
    let _: clock::Accepted = wall.into();
}

mod program;
use program::*;
use worth_http::{Error, WorthHttpRouter};

fn main() -> Result<(), Error> {
    let mut routes = WorthHttpRouter::<Store>::new();
    routes.query::<Stock, OtherCodec>("/items")?;
    Ok(())
}

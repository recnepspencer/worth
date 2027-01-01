mod program;
use program::*;
use worth_http::{Error, WorthHttpRouter};

fn main() -> Result<(), Error> {
    let mut routes = WorthHttpRouter::<Foreign>::new();
    routes.query::<Stock>("/items")?;
    routes.action::<Order>("/order")?;
    Ok(())
}

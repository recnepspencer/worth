mod program;
use program::*;
use worth_http::{Error, WorthHttpRouter};

fn main() -> Result<(), Error> {
    let mut routes = WorthHttpRouter::<Foreign>::new();
    routes.query::<Stock, Json>("/items")?;
    routes.action::<Order, Json>("/order", |_, _| Ok(()))?;
    Ok(())
}

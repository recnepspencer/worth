mod program;
use program::*;
use worth_http::{BlobTarget, Error, WorthHttpRouter};
use worth_query_decl::EntityRef;
use worth_query_host::MAIN;

fn main() -> Result<(), Error> {
    let mut routes = WorthHttpRouter::<Store>::new();
    let item = EntityRef::<Item>::new(worth_query_decl::EntityId::new(
        worth_query_decl::lowering::TableId::new(1),
        1,
        0,
    ))
    .unwrap();
    routes.blob::<NamedOrder, _, _, _>("/file", BlobTarget::Fixed(MAIN, item), Item::FILE, [1; 32])?;
    Ok(())
}

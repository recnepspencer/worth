use worth_query_decl::WorthEntity;

// A folder owned by a folder would let a move make a row its own ancestor;
// an ownership cycle among entity types does not compile.
#[derive(WorthEntity)]
#[worth(name = "loop.folder", owned_by = Folder)]
pub struct Folder {
    pub depth: u32,
}

fn main() {}

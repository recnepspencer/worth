use worth_query_decl::WorthSchema;

// A folder owned by a folder would let a move make a row its own ancestor;
// an ownership cycle among entity types does not compile.
#[derive(WorthSchema)]
#[worth(entity = "loop.folder", owned_by = Folder)]
pub struct Folder {
    pub depth: u32,
}

fn main() {}

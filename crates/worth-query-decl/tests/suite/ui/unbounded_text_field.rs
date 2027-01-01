use worth_query_decl::{BoundedString, WorthEntity};
use worth_query_decl::lowering::{PageSpec, WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "acme.book")]
pub struct Book {
    pub title: BoundedString<64>,
}

#[worth_query_decl::listing(name = "acme.by_title", from = Book, public)]
pub struct ByTitle {
    #[worth(on = title)]
    pub title: Option<String>,
}

fn main() {}

use worth_query_decl::{BoundedString, WorthQuery, WorthEntity};
use worth_query_decl::lowering::{WorthQuery, WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "acme.book")]
pub struct Book {
    pub title: BoundedString<64>,
}

#[derive(WorthQuery)]
#[worth(name = "acme.by_title", from = Book, public)]
pub struct ByTitle {
    #[worth(on = title)]
    pub title: Option<String>,
}

fn main() {}

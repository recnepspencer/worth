use worth_query_decl::{BoundedString, WorthQuery, WorthEntity};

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

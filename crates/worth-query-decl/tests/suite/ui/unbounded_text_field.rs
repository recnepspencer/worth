use worth_query_decl::{BoundedString, WorthQuery, WorthSchema};

#[derive(WorthSchema)]
#[worth(entity = "acme.book")]
pub struct Book {
    pub title: BoundedString<64>,
}

#[derive(WorthQuery)]
#[worth(query = "acme.by_title", from = Book)]
pub struct ByTitle {
    #[worth(on = title)]
    pub title: Option<String>,
}

fn main() {}

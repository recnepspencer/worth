use worth_macros::WorthQuery;

#[derive(WorthQuery)]
#[worth(
    name = "desk.books",
    from = Book,
    public,
    filter_profile = ExpressionProfile::engineering(),
    select(Book::PRICE)
)]
struct Books;

fn main() {}

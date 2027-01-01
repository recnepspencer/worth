

#[worth_macros::listing(name = "desk.books",
    from = Book,
    public,
    filter_profile = ExpressionProfile::engineering(),
    select(Book::PRICE))]
struct Books;

fn main() {}

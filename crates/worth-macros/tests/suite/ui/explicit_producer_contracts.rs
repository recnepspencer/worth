#[derive(worth_macros::WorthProducer)]
#[worth(name = "desk.total", subject = Book, reads(Book::PRICE))]
struct Total;

#[derive(worth_macros::WorthRecipe)]
#[worth(name = "desk.quote", subject = Book, output = i64)]
struct Quote;

#[derive(worth_macros::WorthRecipe)]
#[worth(name = "desk.estimate", question = Selection)]
struct Estimate;

#[derive(worth_macros::WorthApprovalCase)]
#[worth(name = "desk.review", subject = Book, reads(Book::PRICE))]
struct Review;

fn main() {}

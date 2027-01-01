#[derive(worth_macros::WorthProducer)]
#[worth(name = "desk.total", subject = Book, reads(Book::PRICE))]
struct Total;

#[worth_macros::question(name = "desk.quote", subject = Book, output = i64)]
struct Quote;

#[worth_macros::question(name = "desk.estimate", question = Selection)]
struct Estimate;

fn main() {}

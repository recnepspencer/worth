#[derive(worth_macros::WorthEntity)]
#[worth(entity = "desk.book")]
struct Book { price: i64 }

#[derive(worth_macros::WorthRelation)]
#[worth(relation = "desk.owns", from = Book, to = Lot)]
struct Owns;

#[derive(worth_macros::WorthProducer)]
#[worth(producer = "desk.total", subject = Book, output = i64)]
struct Total;

#[derive(worth_macros::WorthAction)]
#[worth(action(name = "desk.close", writes(Book)))]
struct Close {}

fn main() {}

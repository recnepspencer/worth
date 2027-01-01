#[derive(worth_macros::WorthProducer)]
#[worth(name = "acme.settled", subject = Order, question = Ask, output = u64)]
pub struct SettledWithQuestion;

#[worth_macros::question(name = "acme.recipe", question = Ask, subject = Order, output = u64)]
pub struct RecipeWithSubject;

#[worth_macros::read(name = "acme.item", reads(Order::NUMBER))]
pub fn item(r: &Reads) -> Answer<u64> { Ok(0) }

fn main() {}

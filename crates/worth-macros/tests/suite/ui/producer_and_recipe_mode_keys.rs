#[derive(worth_macros::WorthProducer)]
#[worth(name = "acme.settled", subject = Order, question = Ask, output = u64)]
pub struct SettledWithQuestion;

#[worth_macros::question(name = "acme.recipe", question = Ask, subject = Order, output = u64)]
pub struct RecipeWithSubject;

fn main() {}

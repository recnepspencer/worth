#[derive(worth_macros::WorthProducer)]
#[worth(name = "acme.settled", subject = Order, question = Ask, output = u64)]
pub struct SettledWithQuestion;

#[derive(worth_macros::WorthRecipe)]
#[worth(name = "acme.recipe", question = Ask, subject = Order, output = u64)]
pub struct RecipeWithSubject;

fn main() {}

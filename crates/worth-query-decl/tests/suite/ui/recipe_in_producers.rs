use worth_query_decl::*;

#[derive(WorthEntity)]
#[worth(name = "desk.book")]
struct Book { price: i64 }

#[derive(WorthRecipe)]
#[worth(name = "desk.quote", question = EntityRef<Book>, output = i64, reads(Book::PRICE))]
struct Quote;

worth_program! {
    struct Desk;
    name: "desk", entities: [Book], producers: [Quote],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}
fn main() {}

use worth_query_decl::*;

#[derive(WorthEntity)]
#[worth(name = "desk.book")]
struct Book { price: i64 }

worth_program! {
    struct Desk;
    name: "desk", relations: [Book],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}
fn main() {}

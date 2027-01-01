use worth_query_host::{read, Answer, Reads};

worth_query_decl::worth_program! {
    pub struct Shop;
    name:"shop",
    declare:[Insert],
    authorization:worth_query_decl::BranchAuthorization::all_from(worth_query_decl::RebacPolicy::new()),
}
#[read(program = Shop,name = "shop.insert")]
pub fn insert(r: &Reads) -> Answer<()> {
    r.insert(())
}

fn main() {}

use worth_query_decl::WorthEntity;

#[derive(WorthEntity)]
#[worth(name = "acme.reading")]
pub struct Reading {
    pub celsius: f64,
}

fn main() {}

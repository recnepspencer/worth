use worth_query_decl::WorthSchema;

#[derive(WorthSchema)]
#[worth(entity = "acme.reading")]
pub struct Reading {
    pub celsius: f64,
}

fn main() {}

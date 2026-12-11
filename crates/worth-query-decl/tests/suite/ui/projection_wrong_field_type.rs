use worth_query_decl::{BoundedString, WorthProjection, WorthSchema};

#[derive(WorthSchema)]
#[worth(entity = "fence.account")]
pub struct Account {
    pub label: BoundedString<8>,
    pub limit: i64,
}

#[derive(WorthProjection)]
#[worth(of = Account)]
pub struct Labelled {
    pub label: BoundedString<8>,
}

#[derive(WorthProjection)]
#[worth(of = Account)]
pub struct Limited {
    pub limit: u32,
}

fn main() {}

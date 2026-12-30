use worth_query_decl::WorthSchema;
type Byte = u8;
#[derive(WorthSchema)]
#[worth(entity = "stock.list", structural)]
pub struct List {
    pub code: [Byte; 32],
}

fn main() {}

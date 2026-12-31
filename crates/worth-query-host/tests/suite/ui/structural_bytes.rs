use worth_query_decl::WorthEntity;
type Byte = u8;
#[derive(WorthEntity)]
#[worth(name = "stock.list", structural)]
pub struct List {
    pub code: [Byte; 32],
}

fn main() {}

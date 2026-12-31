use worth_query_decl::WorthBinaryValue;
type Text = String;
#[derive(WorthBinaryValue)]
#[worth(name = "stock.note", structural)]
pub struct Note {
    pub text: Option<Text>,
}

fn main() {}

use worth_query_decl::WorthBinaryValue;
type Text = String;
#[derive(WorthBinaryValue)]
#[worth(namespace = "stock.note", structural)]
pub struct Note {
    pub text: Option<Text>,
}

fn main() {}

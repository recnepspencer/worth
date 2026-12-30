use pick_parts::*;
use worth_query_decl::*;

#[derive(WorthSchema)]
#[worth(entity = "pick.datum")]
pub struct Datum {
    #[worth(weak_ref = "saved")]
    pub pick: NamedRef<Names>,
}

fn main() {}

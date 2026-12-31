use std::sync::Arc;
use worth_query_decl::{WorthBinaryValue, WorthEntity};

type AliasString = String;
type AliasArcStr = Arc<str>;

#[derive(WorthBinaryValue)]
#[worth(name = "acme.bad_alias_string")]
pub struct BadAliasString {
    pub text: AliasString,
}

#[derive(WorthBinaryValue)]
#[worth(name = "acme.bad_arc_str")]
pub struct BadArcStr {
    pub text: Arc<str>,
}

#[derive(WorthBinaryValue)]
#[worth(name = "acme.bad_alias_arc")]
pub struct BadAliasArc {
    pub text: Option<AliasArcStr>,
}

#[derive(WorthEntity)]
#[worth(name = "acme.bad_entity_alias")]
pub struct BadEntityAlias {
    pub text: AliasString,
    pub shared: AliasArcStr,
}

fn main() {}

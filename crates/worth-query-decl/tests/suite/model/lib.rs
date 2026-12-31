//! The first domain owns its types and has no knowledge of an application.
#![forbid(unsafe_code)]
use worth_query_decl::{worth_part, WorthEntity, WorthIndex};

#[derive(WorthEntity)]
#[worth(name = "cad.body")]
pub struct Body {
    pub volume: i64,
}

#[derive(WorthIndex)]
#[worth(name = "cad.by_volume", on = Body, ordered(volume))]
pub struct ByVolume;

worth_part! {
    pub struct Model;
    declare: [Body, ByVolume],
}

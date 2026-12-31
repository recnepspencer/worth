//! The first domain owns its types and has no knowledge of an application.
#![forbid(unsafe_code)]
use worth_query_decl::{worth_part, WorthEntity, WorthManagedIndex};

#[derive(WorthEntity)]
#[worth(name = "cad.body")]
pub struct Body {
    pub volume: i64,
}

#[derive(WorthManagedIndex)]
#[worth(name = "cad.by_volume", on = Body, ordered(volume))]
pub struct ByVolume;

worth_part! {
    pub struct Model;
    entities: [Body],
    indexes: [ByVolume],
}

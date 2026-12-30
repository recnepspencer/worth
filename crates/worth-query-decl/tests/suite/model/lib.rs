//! The first domain owns its types and has no knowledge of an application.
#![forbid(unsafe_code)]
use worth_query_decl::{worth_part, WorthManagedIndex, WorthSchema};

#[derive(WorthSchema)]
#[worth(entity = "cad.body")]
pub struct Body {
    pub volume: i64,
}

#[derive(WorthManagedIndex)]
#[worth(index = "cad.by_volume", on = Body, ordered(volume))]
pub struct ByVolume;

worth_part! {
    pub struct Model;
    entities: [Body],
    indexes: [ByVolume],
}

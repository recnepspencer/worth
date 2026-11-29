//! Complete sole-root retirement retains field absence without borrowing collateral truth.
use super::*;
use sparse::annotation::{AnnotationNote};
use worth_query_decl::facade::application_aftermath::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
pub mod correction;
pub mod restore;
pub mod retire;
pub struct Family;
impl ApplicationAuthoredCorrectionFamily<Schema> for Family {
    const IDENTITY: &'static str = "native-record-patterns.complete-family.v1";
    type Entity = Record;
    fn logical_key() -> ApplicationAuthoredLogicalKey<Schema, Record> {
        ApplicationAuthoredLogicalKey::from_field(select_field::<_, _, _, String, _, _>(
            PatternModel,
            Record,
            Identity,
            "Key",
        ))
    }
}
#[derive(Clone, Debug, WorthValue)]
#[worth_value(crate = "worth_query_decl::facade::application_schema")]
pub struct Image {
    key: String,
    row: query::Row,
    annotation: Option<u64>,
    note: Option<u64>,
}
pub fn loci() -> Vec<DeclaredPreImageLocus<Schema>> {
    vec![
        DeclaredPreImageLocus::from_field(select_field::<_, _, _, String, _, _>(
            PatternModel,
            Record,
            Identity,
            "Key",
        )),
        DeclaredPreImageLocus::from_field(select_field::<_, _, _, u64, _, _>(
            PatternModel,
            Record,
            First,
            "FirstValue",
        )),
        DeclaredPreImageLocus::from_field(select_field::<_, _, _, u64, _, _>(
            PatternModel,
            Record,
            Second,
            "SecondValue",
        )),
        DeclaredPreImageLocus::from_field(select_field::<_, _, _, u64, _, _>(
            PatternModel,
            Record,
            Second,
            "SecondRequired",
        )),
        DeclaredPreImageLocus::from_field(select_field::<_, _, _, u64, _, _>(
            PatternModel,
            Record,
            Third,
            "ThirdValue",
        )),
        DeclaredPreImageLocus::from_field(select_field::<_, _, _, u64, _, _>(
            PatternModel,
            Record,
            crate::aspect_patterns::one_of::sparse::annotation::Annotation,
            "Value",
        )),
        DeclaredPreImageLocus::from_field(select_field::<_, _, _, u64, _, _>(
            PatternModel,
            Record,
            crate::aspect_patterns::one_of::sparse::annotation::Annotation,
            "Note",
        )),
    ]
}

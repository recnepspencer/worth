//! An optional row with independently protected and editable columns.
use super::fragment_fixture::*;
use worth_query_decl::facade::application_schema::fragment::select_field;

pub struct MixedNote;
impl Aspect for MixedNote {
    const NAME: &'static str = "mixed_note";
    type Row = MixedNoteRow;
}

#[derive(Debug, Eq, PartialEq)]
pub struct MixedNoteRow {
    pub key: u64,
    pub content: Option<u64>,
}
impl Record<MixedNoteRow> for Bindings {
    fn record() -> impl Shape<MixedNoteRow, Self> {
        field("key", |row: &MixedNoteRow| row.key)
            .posture(ColumnPosture::Key)
            .and("content", |row: &MixedNoteRow| row.content)
            .build(|key, content, _: &mut ValueDecodeAdmission<'_>| {
                Ok::<_, std::convert::Infallible>(MixedNoteRow { key, content })
            })
    }
}
pub struct ContentKey;
impl ColumnKey for ContentKey {
    type Fragment = Fixture;
    type Entity = Item;
    type Aspect = MixedNote;
    type Value = u64;
    const PATH: &'static str = "content";
}
pub const CONTENT: Column<ContentKey> = Column::new();
pub struct MixedNoteKey;
impl ColumnKey for MixedNoteKey {
    type Fragment = Fixture;
    type Entity = Item;
    type Aspect = MixedNote;
    type Value = u64;
    const PATH: &'static str = "key";
}
pub const KEY: Column<MixedNoteKey> = Column::new();

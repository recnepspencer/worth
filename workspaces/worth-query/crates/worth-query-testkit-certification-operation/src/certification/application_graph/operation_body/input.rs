//! A real stateful serializer exposes any accidental second input encoding.
pub use serde::{ser::SerializeStruct, Serialize, Serializer};
pub use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
pub use worth_query_host::facade::declaration::application_schema::{
    ApplicationDeclaredInputMember, ApplicationStructuredValueBinding, ApplicationValueValidationDenial,
};

#[derive(Clone, Default)]
pub struct SetRetentionInput {
    pub identity: String,
    pub draft_note: super::schema::DraftNote,
    pub retention_days: u64,
    pub serialization_calls: Option<Arc<AtomicU64>>,
}
impl Serialize for SetRetentionInput {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let later = self
            .serialization_calls
            .as_ref()
            .map_or(0, |calls| calls.fetch_add(1, Ordering::SeqCst));
        let mut record = serializer.serialize_struct("SetRetentionInput", 3)?;
        record.serialize_field("identity", &self.identity)?;
        record.serialize_field("draft_note", self.draft_note.as_str())?;
        record.serialize_field("retention_days", &(self.retention_days + later * 1000))?;
        record.end()
    }
}
const DRAFT_NOTE: ApplicationDeclaredInputMember =
    ApplicationDeclaredInputMember::required_from_binding_macro(
        "draft_note",
        |input: &SetRetentionInput| &raw const input.draft_note,
    );
const RETENTION_DAYS: ApplicationDeclaredInputMember =
    ApplicationDeclaredInputMember::required_from_binding_macro(
        "retention_days",
        |input: &SetRetentionInput| &raw const input.retention_days,
    );
// These two declared numeric names deliberately disagree with the custom
// serializer, so the courts still exercise native capture validation.
const WRONG_FAMILY: ApplicationDeclaredInputMember =
    ApplicationDeclaredInputMember::required_from_binding_macro(
        "identity",
        |input: &SetRetentionInput| &raw const input.retention_days,
    );
const MISSING_MEMBER: ApplicationDeclaredInputMember =
    ApplicationDeclaredInputMember::required_from_binding_macro(
        "missing",
        |input: &SetRetentionInput| &raw const input.retention_days,
    );

pub struct BodyInputBinding<const MODE: u64>;
impl<const MODE: u64> ApplicationStructuredValueBinding for BodyInputBinding<MODE> {
    type Value = SetRetentionInput;
    const IDENTITY_NAME: &'static str = "worth.query.body-court.input.v1";
    const RETAIN_CANONICAL_INPUT: bool = MODE != 103;
    const DECLARED_INPUT_FIELDS: &'static [ApplicationDeclaredInputMember] = match MODE {
        101 | 111 => &[DRAFT_NOTE, RETENTION_DAYS, WRONG_FAMILY],
        102 | 112 => &[DRAFT_NOTE, RETENTION_DAYS, MISSING_MEMBER],
        _ => &[DRAFT_NOTE, RETENTION_DAYS],
    };
    fn validate(_: &SetRetentionInput) -> Result<(), ApplicationValueValidationDenial> {
        Ok(())
    }
}

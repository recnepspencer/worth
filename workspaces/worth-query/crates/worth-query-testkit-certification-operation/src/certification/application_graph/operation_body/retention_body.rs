//! One authored retention operation; output-only preservation is not a dummy write.
pub use super::{binding::BodyBinding, output::ScopeOutput, schema::*};
pub use worth_query_host::facade::declaration::application_schema::*;

pub fn body<const DESTINATION: u64>(
) -> ApplicationOperationBody<DocumentRetentionSchema<DESTINATION>, SetRetention, SetRetentionInput>
{
    if matches!(DESTINATION, 120..=125) {
        return super::retirement::declaration::body::<DESTINATION>();
    }
    if matches!(DESTINATION, 110..=116) {
        return super::input_expectation::body::<DESTINATION>();
    }
    if matches!(DESTINATION, 37 | 38) {
        return SetRetention::reference().body()
            .in_scope(Document::reference()).unwrap()
            .preserve_related_output::<super::output::related::binding::RelatedBinding<DESTINATION>, super::output::related::RelatedOutput<DESTINATION>>(DocumentMembers::reference()).unwrap()
            .finish().unwrap();
    }
    if DESTINATION == 31 {
        return SetRetention::reference()
            .body()
            .in_scope(Document::reference())
            .unwrap()
            .preserve_scope_output::<BodyBinding<DESTINATION>, ScopeOutput<DESTINATION>>()
            .unwrap()
            .finish()
            .unwrap();
    }
    let authored_destination = if matches!(DESTINATION, 24..=29) {
        20
    } else {
        DESTINATION
    };
    let body = SetRetention::reference::<DocumentRetentionSchema<DESTINATION>>()
        .body()
        .expect(DocumentRetentionField::at("DocumentRetentionField"), 7)
        .unwrap();
    let body = if DESTINATION == 30 {
        body.in_scope(Document::reference()).unwrap()
    } else {
        body
    };
    let body = if DESTINATION >= 100 {
        body.assign_input(
            DocumentRetentionField::at("DocumentRetentionField"),
            worth_query_host::facade::declaration::application_schema::InputMember::required(
                match DESTINATION { 101 => "identity", 102 => "missing", _ => "retention_days" },
                |input: &SetRetentionInput| &input.retention_days,
            ),
        )
        .unwrap()
    } else {
        body.assign(
            DocumentRetentionField::at("DocumentRetentionField"),
            authored_destination,
        )
        .unwrap()
    };
    if matches!(DESTINATION, 20 | 21 | 23..=29 | 36) {
        let creation = body
            .create_in_scope(Audit::reference(), "audit")
            .unwrap()
            .initialize_input(AuditIdentityField::at("AuditIdentityField"), "identity")
            .unwrap()
            .initialize(
                AuditRetentionField::at("AuditRetentionField"),
                authored_destination,
            )
            .unwrap();
        let creation = creation
            .link_from_scope(DocumentMembers::reference(), "audit-owner")
            .unwrap();
        let creation = if DESTINATION == 36 {
            creation
                .initialize_from_principal_identity::<BodyBinding<DESTINATION>>(
                    AuditActorField::at("AuditActorField"),
                )
                .unwrap()
        } else {
            creation
        };
        let creation = if DESTINATION == 23 {
            creation
                .initialize_from_scope(
                    DocumentAuditSourceField::at("DocumentAuditSourceField"),
                    AuditPriorRetentionField::at("AuditPriorRetentionField"),
                )
                .unwrap()
        } else {
            creation
                .initialize_from_scope(
                    DocumentRetentionField::at("DocumentRetentionField"),
                    AuditPriorRetentionField::at("AuditPriorRetentionField"),
                )
                .unwrap()
        };
        creation.finish().unwrap()
    } else {
        body.finish().unwrap()
    }
}

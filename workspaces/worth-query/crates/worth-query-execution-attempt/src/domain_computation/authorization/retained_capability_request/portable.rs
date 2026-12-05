//! Durable, bounded form of the exact request authorized at workflow approval.
use worth_query_declaration::archive_decode_authority::ARCHIVE_DECODE;
pub mod context_inventory;
pub mod encoding;

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use worth_foundational::facade::{AspectValue, InternedString};
use worth_query_declaration::facade::application_capability::{
    ApplicationCapabilityRelationBinding,
    WorthQueryPortableApplicationCapabilityRelationBindingParts,
};
use worth_relational::facade::identity::EntityId;

use super::{WorthQueryCapabilityContextKey, WorthQueryRetainedCapabilityRequest};

const PORTABLE_VERSION: u8 = 2;
pub const MAXIMUM_PORTABLE_BYTES: usize = 64 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PortableRequest<Entries = Vec<(WorthQueryCapabilityContextKey, EntityId)>> {
    version: u8,
    recorded_actor: RecordedActorRequest,
    capability_identity: worth_foundational_identities::facade::CanonicalDigestId,
    principal: EntityId,
    resource: EntityId,
    resource_entity: String,
    elevation: Option<EntityId>,
    action: AspectValue,
    purpose: AspectValue,
    related_relation: Option<PortableRelation>,
    related: Option<EntityId>,
    field: Option<AspectValue>,
    magnitude: Option<AspectValue>,
    cardinality: u32,
    context_name: String,
    context_type: String,
    context: Entries,
}

#[derive(Serialize, Deserialize)]
enum RecordedActorRequest {
    NotApplicable,
    Native(String),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PortableRelation {
    relation: String,
    from: String,
    to: String,
}

#[derive(Debug)]
pub enum WorkflowApprovalRequestEncodingDenial {
    TooLarge,
    NonPortableValue,
    InvalidRequest,
    Native(Box<worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial>),
}

impl std::fmt::Display for WorkflowApprovalRequestEncodingDenial {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str(match self {
            Self::TooLarge => "Workflow approval request exceeds its encoding limit.",
            Self::NonPortableValue => "Workflow approval request contains a nonportable value.",
            Self::InvalidRequest => "Workflow approval request is invalid.",
            Self::Native(_) => "Workflow approval request encoding was stopped.",
        })
    }
}

impl std::error::Error for WorkflowApprovalRequestEncodingDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Native(cause) => Some(cause.as_ref()),
            _ => None,
        }
    }
}

#[derive(Debug)]
pub enum WorkflowApprovalRequestDecodingDenial {
    InvalidRequest,
    Json(ApprovalJsonDenial),
    Actor(Box<worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial>),
}

impl std::fmt::Display for WorkflowApprovalRequestDecodingDenial {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str(match self {
            Self::InvalidRequest => "Workflow approval request is invalid.",
            Self::Json(_) => "Workflow approval request JSON was rejected.",
            Self::Actor(_) => "Workflow approval request decoding was stopped.",
        })
    }
}

impl std::error::Error for WorkflowApprovalRequestDecodingDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidRequest => None,
            Self::Json(cause) => Some(cause),
            Self::Actor(cause) => Some(cause.as_ref()),
        }
    }
}

pub struct ApprovalJsonDenial(serde_json::Error);

impl std::fmt::Debug for ApprovalJsonDenial {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output
            .debug_struct("ApprovalJsonDenial")
            .field("category", &self.0.classify())
            .field("line", &self.0.line())
            .field("column", &self.0.column())
            .finish()
    }
}

impl std::fmt::Display for ApprovalJsonDenial {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("Workflow approval JSON was rejected.")
    }
}

impl std::error::Error for ApprovalJsonDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

impl From<serde_json::Error> for WorkflowApprovalRequestDecodingDenial {
    fn from(cause: serde_json::Error) -> Self {
        Self::Json(ApprovalJsonDenial(cause))
    }
}

impl From<worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial>
    for WorkflowApprovalRequestDecodingDenial
{
    fn from(
        cause: worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial,
    ) -> Self {
        Self::Actor(Box::new(cause))
    }
}
impl From<()> for WorkflowApprovalRequestDecodingDenial {
    fn from(_: ()) -> Self {
        Self::InvalidRequest
    }
}

impl WorthQueryRetainedCapabilityRequest {
    pub fn decode_workflow_approval_request(
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        encoded: &str,
    ) -> Result<Self, WorkflowApprovalRequestDecodingDenial> {
        if encoded.len() > MAXIMUM_PORTABLE_BYTES {
            return Err(WorkflowApprovalRequestDecodingDenial::InvalidRequest);
        }
        let text_bytes = encoded.len().checked_mul(3).ok_or(())?;
        let text_funding =
            crate::domain_computation::primary_graph::workflow::actor::fund_actor_codec(
                execution, text_bytes,
            )
            .map_err(|cause| WorkflowApprovalRequestDecodingDenial::Actor(Box::new(cause)))?;
        let inventory: PortableRequest<context_inventory::ContextCount> =
            serde_json::from_str(encoded)?;
        if inventory.version != PORTABLE_VERSION {
            return Err(().into());
        }
        let entries = inventory.context.0;
        drop(inventory);
        // serde JSON sequence has no length hint. Vec's nonzero-size initial
        // capacity is at most4 and growth is geometric. The decoded sorted
        // Vec itself is retained; no unquoted BTreeMap nodes are allocated.
        let slots = if entries == 0 {
            0
        } else {
            entries.checked_next_power_of_two().ok_or(())?.max(4)
        };
        let bytes = Some(slots)
            .and_then(|slots| {
                slots.checked_mul(std::mem::size_of::<(
                    WorthQueryCapabilityContextKey,
                    EntityId,
                )>())
            })
            .ok_or(())?;
        let context_funding =
            crate::domain_computation::primary_graph::workflow::actor::fund_actor_codec(
                execution, bytes,
            )
            .map_err(|cause| WorkflowApprovalRequestDecodingDenial::Actor(Box::new(cause)))?;
        let portable: PortableRequest = serde_json::from_str(encoded)?;
        crate::domain_computation::primary_graph::workflow::actor::encoding::check_live(execution)?;
        validate_portable(&portable).map_err(|cause| {
            worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial::approval_encoding_rejected(
                "workflow approval request validation", cause,
            )
        })?;
        let context = super::context::RetainedContext::decoded(portable.context)?;
        let related_relation = portable.related_relation.map(|parts| {
            ApplicationCapabilityRelationBinding::from_untrusted_parts(
                ARCHIVE_DECODE,
                WorthQueryPortableApplicationCapabilityRelationBindingParts {
                    relation: parts.relation,
                    from: parts.from,
                    to: parts.to,
                },
            )
        });
        Ok(Self {
            recorded_actor: match portable.recorded_actor {
                RecordedActorRequest::NotApplicable => None,
                RecordedActorRequest::Native(encoded) if !encoded.is_empty() => Some(Arc::new(
                    crate::domain_computation::primary_graph::application_attempt::workflow_transition_program::WorkflowRecordedActorObservation::decode(execution, &encoded)
                        .map_err(|cause| WorkflowApprovalRequestDecodingDenial::Actor(Box::new(cause)))?)),
                RecordedActorRequest::Native(_) => return Err(WorkflowApprovalRequestDecodingDenial::InvalidRequest),
            },
            principal: portable.principal,
            capability_identity: *portable.capability_identity.bytes(),
            resource: portable.resource,
            data: Arc::new(super::RetainedCapabilityRequestData {
            _codec_funding: Some((text_funding, context_funding)),
            resource_entity: Arc::from(portable.resource_entity),
            elevation: portable.elevation,
            action: portable.action,
            purpose: portable.purpose,
            related_relation,
            related: portable.related,
            field: portable.field,
            magnitude: portable.magnitude,
            cardinality: portable.cardinality,
            context_name: Arc::from(portable.context_name),
            context_type: Arc::from(portable.context_type),
            context,
            }),
        })
    }
}

fn validate_portable(
    portable: &PortableRequest,
) -> Result<(), WorkflowApprovalRequestEncodingDenial> {
    use WorkflowApprovalRequestEncodingDenial::{InvalidRequest, NonPortableValue};
    if portable.version != PORTABLE_VERSION
        || portable.resource_entity.is_empty()
        || portable.context_name.is_empty()
        || portable.context_type.is_empty()
        || portable.related_relation.is_some() != portable.related.is_some()
        || portable.related_relation.as_ref().is_some_and(|relation| {
            relation.relation.is_empty() || relation.from.is_empty() || relation.to.is_empty()
        })
    {
        return Err(InvalidRequest);
    }
    if !portable_value(&portable.action)
        || !portable_value(&portable.purpose)
        || portable
            .field
            .as_ref()
            .is_some_and(|value| !portable_value(value))
        || portable
            .magnitude
            .as_ref()
            .is_some_and(|value| !portable_value(value))
    {
        return Err(NonPortableValue);
    }
    Ok(())
}

fn portable_value(value: &AspectValue) -> bool {
    !matches!(
        value,
        AspectValue::String(InternedString::Symbol(_)) | AspectValue::ContentRef(_)
    )
}

pub mod court_doors_for_test;

#[cfg(test)]
mod tests {
    use super::WorkflowApprovalRequestDecodingDenial;
    use std::error::Error;

    #[test]
    fn approval_decode_retains_the_parse_cause_and_redacts_the_payload() {
        let cause = serde_json::from_str::<u8>(r#""credential-payload""#)
            .expect_err("a string cannot be decoded as a byte");
        let denial = WorkflowApprovalRequestDecodingDenial::from(cause);
        let codec = denial.source().expect("the denial retains the codec");
        let parse = codec
            .source()
            .and_then(|source| source.downcast_ref::<serde_json::Error>())
            .expect("the codec retains the parse error");

        assert!(parse.is_data());
        assert!(!format!("{denial:?}").contains("credential-payload"));
        assert!(!codec.to_string().contains("credential-payload"));
    }
}

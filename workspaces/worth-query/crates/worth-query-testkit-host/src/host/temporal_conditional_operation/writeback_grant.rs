//! A standing grant over a temporal intent and the action that writes its summary.
use super::schema::*;
use crate::facade::host::adapters::TemporalIntent;
use crate::facade::host::schema::IntentFacts;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::{
    application_operation::*,
    application_schema::{fragment::*, *},
    worth_query_mutation_binding, worth_query_standing_grants,
};
use worth_query_host::facade::primary_graph::*;

pub struct WritebackGrant;
impl Entity for WritebackGrant {
    type Placement = worth_query_decl::facade::application_schema::fragment::Inherited;
    const NAME: &'static str = "WritebackGrant";
    type Aspects = (GrantFacts,);
    type Relations = (GrantIntent,);
}
impl WritebackGrant {
    pub fn reference() -> ApplicationEntityRef<TemporalHostSchema, Self> {
        entity(TemporalModel, Self)
    }
}

pub struct GrantHolder;
impl Relation for GrantHolder {
    const NAME: &'static str = "WritebackGrantHolder";
    type To = WritebackGrant;
}
impl GrantHolder {
    fn reference() -> ApplicationRelationRef<TemporalHostSchema, Self, Principal, WritebackGrant> {
        relation(TemporalModel, Principal, Self)
    }
}

pub struct GrantIntent;
impl Relation for GrantIntent {
    const NAME: &'static str = "WritebackGrantIntent";
    type To = TemporalIntent;
}
impl GrantIntent {
    fn reference() -> ApplicationRelationRef<TemporalHostSchema, Self, WritebackGrant, TemporalIntent> {
        relation(TemporalModel, WritebackGrant, Self)
    }
}

pub struct GrantFacts;
pub struct GrantRow {
    identity: String,
    role: String,
    purpose: String,
    status: String,
}
impl Aspect for GrantFacts {
    const NAME: &'static str = "WritebackGrantFacts";
    type Row = GrantRow;
}
impl Record<GrantRow> for TemporalModelBindings {
    fn record() -> impl Shape<GrantRow, Self> {
        field("GrantIdentity", |row: &GrantRow| row.identity.clone())
            .equality_queryable(true)
            .and("GrantRole", |row: &GrantRow| row.role.clone())
            .equality_queryable(true)
            .and("GrantPurpose", |row: &GrantRow| row.purpose.clone())
            .equality_queryable(true)
            .and("GrantStatus", |row: &GrantRow| row.status.clone())
            .equality_queryable(true)
            .build(|identity, role, purpose, status, _: &mut ValueDecodeAdmission<'_>| {
                Ok::<_, std::convert::Infallible>(GrantRow {
                    identity,
                    role,
                    purpose,
                    status,
                })
            })
    }
}
type GrantField = FieldSelection<TemporalModel, WritebackGrant, GrantFacts, String>;
const ACTIVE: &str = "active";
const ROLE: &str = "summary";
const PURPOSE: &str = "derived-writeback";
const GRANT: &str = "summary-grant";

#[derive(Clone, Debug, worth_foundational::facade::WorthValue)]
pub struct WriteSummary {
    pub intent: String,
    pub text: String,
    pub revoke: bool,
    pub gate: Option<String>,
    pub shared_gate: Option<String>,
    pub rearm_at_revision: Option<u64>,
}
worth_query_structured_value_binding!(pub SummaryInput for WriteSummary {
    identity: "temporal.writeback.summary-input.v1"
});

worth_query_standing_grants! {
    pub mod standing for TemporalHostSchema {
        principal: Principal,
        request: WriteSummary => SummaryInput, input.intent,
        scope: TemporalIntent = select_field::<_, _, _, String, _, _>(crate::facade::host::schema::TemporalModel, TemporalIntent, IntentFacts, "IntentIdentityField"),
        context: SummaryContext,
        provenance: SummaryProvenance,
        grant: WritebackGrant {
            holder: GrantHolder,
            resource: GrantIntent,
            role: select_field::<_, _, _, String, _, _>(TemporalModel, WritebackGrant, GrantFacts, "GrantRole"),
            purpose: select_field::<_, _, _, String, _, _>(TemporalModel, WritebackGrant, GrantFacts, "GrantPurpose") => PURPOSE,
            active: select_field::<_, _, _, String, _, _>(TemporalModel, WritebackGrant, GrantFacts, "GrantStatus") => ACTIVE,
        },
        require_active: [],
        work_budget: 64,
        roles: [pub WritebackCapability / SetSummary = ROLE, unbounded();],
    }
}
use standing::{SetSummary, WritebackCapability};

#[derive(Debug)]
pub struct SummaryWritten;
#[derive(Debug)]
pub enum SummaryDenial {
    Unchanged,
}
worth_query_structured_value_binding!(pub SummaryResult for SummaryWritten {
    identity: "temporal.writeback.summary-result.v1"
});
worth_query_structured_value_binding!(pub SummaryDenialBinding for SummaryDenial {
    identity: "temporal.writeback.summary-denial.v1"
});

fn scope(input: &WriteSummary) -> String {
    input.intent.clone()
}
pub enum SummaryTarget {
    Intent(WorthQueryInvariantMutationTarget<TemporalHostSchema, TemporalIntent>),
    Grant(WorthQueryInvariantMutationTarget<TemporalHostSchema, WritebackGrant>),
}
worth_query_mutation_binding!(
    pub SummaryBinding for WriteSummary, schema TemporalHostSchema,
    identity "temporal.writeback.summary-binding.v1",
    input SummaryInput, operation SetSummary, result SummaryResult,
    idempotency u64, identity "temporal.writeback.summary-key.v1",
    decision SummaryTarget, denial SummaryDenialBinding,
    handler identity "temporal.writeback.summary-handler.v1",
    admission ApplicationCapabilityAdmission<WritebackCapability>,
    program required,
    workflow_requirements ApplicationWorkflowExecutionRequirements::not_applicable(),
    outputs NoApplicationMutationOutputs,
    principal TemporalPrincipalBinding, mapping ExternalMapping, principal_entity Principal,
        principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope IntentIdentityField, field select_field::<_, _, _, String, _, _>(crate::facade::host::schema::TemporalModel, TemporalIntent, IntentFacts, "IntentIdentityField"), value scope,
);
impl ApplicationCapabilityMutationBinding<TemporalHostSchema> for SummaryBinding {
    type Capability = WritebackCapability;
}

pub struct SummaryHandler;
#[path = "writeback_grant/handler.rs"]
mod handler;

pub struct WritebackAccess;
impl Registration<TemporalHostSchema> for WritebackAccess {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<TemporalHostSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<TemporalHostSchema>, ApplicationSchemaDeclarationDenial> {
        let op = SetSummary::reference();
        Ok(standing::members(builder)?
            .operation_read_field(
                op,
                select_field::<_, _, _, String, _, _>(
                    crate::facade::host::schema::TemporalModel,
                    TemporalIntent,
                    IntentFacts,
                    "IntentInputField",
                ),
            )
            .operation_read_field(
                op,
                select_field::<_, _, _, String, _, _>(
                    crate::facade::host::schema::TemporalModel,
                    TemporalIntent,
                    IntentFacts,
                    "IntentGateField",
                ),
            )
            .operation_read_field(
                op,
                select_field::<_, _, _, String, _, _>(
                    crate::facade::host::schema::TemporalModel,
                    TemporalIntent,
                    IntentFacts,
                    "IntentSharedGateField",
                ),
            )
            .operation_read_field(
                op,
                select_field::<_, _, _, u64, _, _>(
                    crate::facade::host::schema::TemporalModel,
                    TemporalIntent,
                    IntentFacts,
                    "IntentRevisionField",
                ),
            )
            .operation_read_field(
                op,
                select_field::<_, _, _, String, _, _>(
                    crate::facade::host::schema::TemporalModel,
                    TemporalIntent,
                    IntentFacts,
                    "IntentLifecycleField",
                ),
            )
            .operation_read_field(
                op,
                select_field::<_, _, _, String, _, _>(TemporalModel, WritebackGrant, GrantFacts, "GrantIdentity"),
            )
            .operation_read_field(
                op,
                select_field::<_, _, _, String, _, _>(TemporalModel, WritebackGrant, GrantFacts, "GrantStatus"),
            )
            .operation_write(
                op,
                select_field::<_, _, _, String, _, _>(
                    crate::facade::host::schema::TemporalModel,
                    TemporalIntent,
                    IntentFacts,
                    "IntentInputField",
                ),
            )
            .operation_write(
                op,
                select_field::<_, _, _, String, _, _>(
                    crate::facade::host::schema::TemporalModel,
                    TemporalIntent,
                    IntentFacts,
                    "IntentGateField",
                ),
            )
            .operation_write(
                op,
                select_field::<_, _, _, String, _, _>(
                    crate::facade::host::schema::TemporalModel,
                    TemporalIntent,
                    IntentFacts,
                    "IntentSharedGateField",
                ),
            )
            .operation_write(
                op,
                select_field::<_, _, _, u64, _, _>(
                    crate::facade::host::schema::TemporalModel,
                    TemporalIntent,
                    IntentFacts,
                    "IntentRevisionField",
                ),
            )
            .operation_write(
                op,
                select_field::<_, _, _, String, _, _>(
                    crate::facade::host::schema::TemporalModel,
                    TemporalIntent,
                    IntentFacts,
                    "IntentLifecycleField",
                ),
            )
            .operation_write(
                op,
                select_field::<_, _, _, String, _, _>(TemporalModel, WritebackGrant, GrantFacts, "GrantStatus"),
            )
            .application_mutation_binding::<SummaryBinding>())
    }
}

pub(super) fn seed(graph: &mut WorthQueryPrimaryGraphBootstrap<TemporalHostSchema>) {
    let key = |value| WorthQueryApplicationEntityKey::new(value).unwrap();
    graph
        .bind_entity(
            WorthQueryApplicationEntitySeed::new(WritebackGrant::reference(), key(GRANT))
                .field(
                    select_field::<_, _, _, String, _, _>(TemporalModel, WritebackGrant, GrantFacts, "GrantIdentity"),
                    GRANT.to_owned(),
                )
                .field(
                    select_field::<_, _, _, String, _, _>(TemporalModel, WritebackGrant, GrantFacts, "GrantRole"),
                    ROLE.to_owned(),
                )
                .field(
                    select_field::<_, _, _, String, _, _>(TemporalModel, WritebackGrant, GrantFacts, "GrantPurpose"),
                    PURPOSE.to_owned(),
                )
                .field(
                    select_field::<_, _, _, String, _, _>(TemporalModel, WritebackGrant, GrantFacts, "GrantStatus"),
                    ACTIVE.to_owned(),
                ),
        )
        .unwrap();
    graph
        .bind_relation(WorthQueryApplicationRelationSeed::new(
            GrantHolder::reference(),
            "summary-holder",
            WorthQueryApplicationEntityKey::new("temporal-host").unwrap(),
            key(GRANT),
        ))
        .unwrap();
    grant_summary_scope(graph, "summary-scope", "intent-row-1");
}

pub(super) fn grant_summary_scope(
    graph: &mut WorthQueryPrimaryGraphBootstrap<TemporalHostSchema>,
    grant: &str,
    row: &str,
) {
    graph
        .bind_relation(WorthQueryApplicationRelationSeed::new(
            GrantIntent::reference(),
            grant,
            WorthQueryApplicationEntityKey::new(GRANT).unwrap(),
            WorthQueryApplicationEntityKey::new(row).unwrap(),
        ))
        .unwrap();
}

impl worth_query_decl::facade::application_schema::OperationWrites<SetSummary> for IntentInputField {}
impl worth_query_decl::facade::application_schema::OperationWrites<SetSummary> for IntentRevisionField {}
impl worth_query_decl::facade::application_schema::OperationWrites<SetSummary> for GrantField {}

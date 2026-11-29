use super::*;

pub struct FinancialIntentParameters;
pub struct IdentitySlot;
pub struct RevisionSlot;
pub struct DueSlot;
pub struct LifecycleSlot;
pub struct InputSlot;
worth_query_portable_type!(IdentitySlot => "worth.query.test.certification.financial.identity_slot.v1");
worth_query_portable_type!(RevisionSlot => "worth.query.test.certification.financial.revision_slot.v1");
worth_query_portable_type!(DueSlot => "worth.query.test.certification.financial.due_slot.v1");
worth_query_portable_type!(LifecycleSlot => "worth.query.test.certification.financial.lifecycle_slot.v1");
worth_query_portable_type!(InputSlot => "worth.query.test.certification.financial.input_slot.v1");

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FinancialIntentResult {
    pub identity: String,
    pub revision: u64,
    pub due: u64,
    pub lifecycle: String,
    pub input: String,
}
worth_query_portable_type!(FinancialIntentResult => "worth.query.test.certification.financial.intent_result.v1");
worth_query_host::facade::worth_query_structured_value_binding!(pub FinancialIntentParametersBinding for FinancialIntentParameters { identity: "FinancialIntentParameters" });
worth_query_host::facade::worth_query_structured_value_binding!(pub FinancialIntentResultBinding for FinancialIntentResult { identity: "worth.query.test.certification.financial.intent_result.v1" });

worth_query_application_query!(
    pub FinancialIntentQuery for FinancialHostSchema,
    identity "FinancialIntentQuery",
    parameters FinancialIntentParametersBinding,
    result FinancialIntentResultBinding,
    scope MarketObservation => "MarketObservation",
    name "financial_intent_query"
);

pub type ResultField<Slot, Field> =
    ApplicationQueryResultFieldRef<FinancialIntentQuery, Slot, FinancialHostSchema, Field>;

pub fn financial_intent_query_definition() -> ApplicationQueryDefinitionBuilder<
    FinancialHostSchema,
    FinancialIntentQuery,
    FinancialIntentParameters,
    FinancialIntentResult,
    MarketObservation,
> {
    let shape = ApplicationQueryResultShapeBuilder::<
        FinancialHostSchema,
        FinancialIntentQuery,
        MarketObservation,
        FinancialIntentResult,
        FinancialIntentResultBinding,
    >::new(MarketObservation::reference())
    .field(identity_result())
    .field(revision_result())
    .field(due_result())
    .field(lifecycle_result())
    .field(input_result())
    .build();
    ApplicationQueryDefinitionBuilder::declare(FinancialIntentQuery::reference())
        .root(MarketObservation::reference())
        .scope(MarketObservation::reference())
        .result_shape(shape)
        .cardinality(ApplicationQueryCardinality::ExactlyOne)
        .disclosure(ApplicationQueryDisclosureContract::public())
        .basis_support(ApplicationQueryBasisSupport::current_and_pinned())
        .lanes(ApplicationQueryLaneEligibility::one_shot())
        .public()
}

impl primary_graph::WorthQueryApplicationProjection<FinancialHostSchema, FinancialIntentQuery>
    for FinancialIntentResult
{
    fn project(
        row: &primary_graph::WorthQueryApplicationProjectionRow<'_, FinancialHostSchema, FinancialIntentQuery>,
    ) -> Result<Self, primary_graph::WorthQueryApplicationProjectionDenial> {
        Ok(Self {
            identity: row.field(identity_result())?,
            revision: row.field(revision_result())?,
            due: row.field(due_result())?,
            lifecycle: row.field(lifecycle_result())?,
            input: row.field(input_result())?,
        })
    }
}

pub fn identity_result() -> ResultField<IdentitySlot, MarketIdentityField> {
    ApplicationQueryResultFieldRef::new(
        "identity",
        select_field::<_, _, _, String, _, _>(FinancialModel, MarketObservation, MarketIdentity, "MarketIdentityField"),
    )
}

pub fn revision_result() -> ResultField<RevisionSlot, MarketRevisionField> {
    ApplicationQueryResultFieldRef::new(
        "revision",
        select_field::<_, _, _, u64, _, _>(FinancialModel, MarketObservation, MarketIdentity, "MarketRevisionField"),
    )
}

pub fn due_result() -> ResultField<DueSlot, MarketDueField> {
    ApplicationQueryResultFieldRef::new(
        "due",
        select_field::<_, _, _, u64, _, _>(FinancialModel, MarketObservation, MarketIdentity, "MarketDueField"),
    )
}

pub fn lifecycle_result() -> ResultField<LifecycleSlot, MarketLifecycleField> {
    ApplicationQueryResultFieldRef::new(
        "lifecycle",
        select_field::<_, _, _, String, _, _>(
            FinancialModel,
            MarketObservation,
            MarketIdentity,
            "MarketLifecycleField",
        ),
    )
}

pub fn input_result() -> ResultField<InputSlot, MarketInputField> {
    ApplicationQueryResultFieldRef::new(
        "input",
        select_field::<_, _, _, String, _, _>(FinancialModel, MarketObservation, MarketIdentity, "MarketInputField"),
    )
}

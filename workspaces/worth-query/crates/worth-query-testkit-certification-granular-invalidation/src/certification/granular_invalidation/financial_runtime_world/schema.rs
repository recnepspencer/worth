#[path = "schema/records.rs"]
mod storage_model;
pub use storage_model::*;
pub use worth_query_host::facade::declaration::application_query::{
    ApplicationQueryBasisSupport, ApplicationQueryCardinality, ApplicationQueryDefinitionBuilder,
    ApplicationQueryDisclosureContract, ApplicationQueryLaneEligibility, ApplicationQueryResultFieldRef,
    ApplicationQueryResultShapeBuilder,
};
pub use worth_query_host::facade::{declaration, primary_graph};
pub use worth_query_host::facade::{
    worth_query_application_query, worth_query_operation, worth_query_operation_reads, worth_query_operation_writes,
    worth_query_portable_type,
};

use worth_query_host::facade::declaration::application_schema::fragment::select_field;
use worth_query_host::facade::declaration::application_schema::fragment::RecordSelection;
use worth_query_host::facade::declaration::application_schema::{
    fragment::{self, *},
    *,
};
#[derive(Clone, Copy)]
pub struct FinancialHostSchema;
impl Fragment for FinancialHostSchema {
    type Truth = Branched;
    const NAME: &'static str = "FinancialHostSchema";
    type Bindings = NoBindings;
    type Members = (FinancialModel, Contracts);
}
impl ApplicationSchema for FinancialHostSchema {
    const OWNER: &'static str = "granular_financial_courtroom";
    const NAME: &'static str = <Self as Fragment>::NAME;
    const MAJOR: u32 = 1;
    const MINOR: u32 = 0;
    fn declaration() -> Result<ApplicationSchemaDeclaration<Self>, ApplicationSchemaDeclarationDenial> {
        fragment::declare(Self)
    }
}
impl FinancialHostSchema {
    pub fn declaration() -> Result<ApplicationSchemaDeclaration<Self>, ApplicationSchemaDeclarationDenial> {
        <Self as ApplicationSchema>::declaration()
    }
}
pub struct Contracts;
impl Registration<FinancialHostSchema> for Contracts {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<FinancialHostSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<FinancialHostSchema>, ApplicationSchemaDeclarationDenial> {
        Ok(schema
            .principal_binding(FinancialPrincipalBinding::reference())
            .operation(
                ExecuteFinancial::reference()
                    .definition()
                    .no_external_effect()
                    .no_aftermath()
                    .finish(),
            )
            .operation(
                AmendMarket::reference()
                    .definition()
                    .no_external_effect()
                    .no_aftermath()
                    .finish(),
            )
            .operation_projection_work_budget(ExecuteFinancial::reference(), 16)
            .operation_read_field(
                ExecuteFinancial::reference(),
                select_field::<_, _, _, String, _, _>(
                    FinancialModel,
                    MarketObservation,
                    MarketIdentity,
                    "MarketIdentityField",
                ),
            )
            .operation_read_field(
                ExecuteFinancial::reference(),
                select_field::<_, _, _, u64, _, _>(
                    FinancialModel,
                    MarketObservation,
                    MarketIdentity,
                    "MarketRevisionField",
                ),
            )
            .operation_read_field(
                ExecuteFinancial::reference(),
                select_field::<_, _, _, String, _, _>(
                    FinancialModel,
                    MarketObservation,
                    MarketIdentity,
                    "MarketLifecycleField",
                ),
            )
            .operation_read_field(
                ExecuteFinancial::reference(),
                select_field::<_, _, _, u64, _, _>(FinancialModel, MarketObservation, RiskFacts, "RiskValueField"),
            )
            .operation_write(
                ExecuteFinancial::reference(),
                select_field::<_, _, _, u64, _, _>(
                    FinancialModel,
                    MarketObservation,
                    MarketIdentity,
                    "MarketRevisionField",
                ),
            )
            .operation_write(
                ExecuteFinancial::reference(),
                select_field::<_, _, _, String, _, _>(
                    FinancialModel,
                    MarketObservation,
                    MarketIdentity,
                    "MarketLifecycleField",
                ),
            )
            .operation_write(
                ExecuteFinancial::reference(),
                select_field::<_, _, _, u64, _, _>(FinancialModel, MarketObservation, RiskFacts, "RiskValueField"),
            )
            .operation_projection_work_budget(AmendMarket::reference(), 16)
            .operation_read_field(
                AmendMarket::reference(),
                select_field::<_, _, _, u64, _, _>(
                    FinancialModel,
                    MarketObservation,
                    MarketIdentity,
                    "MarketRevisionField",
                ),
            )
            .operation_read_field(
                AmendMarket::reference(),
                select_field::<_, _, _, u64, _, _>(FinancialModel, MarketObservation, MarketIdentity, "MarketDueField"),
            )
            .operation_read_field(
                AmendMarket::reference(),
                select_field::<_, _, _, String, _, _>(
                    FinancialModel,
                    MarketObservation,
                    MarketIdentity,
                    "MarketLifecycleField",
                ),
            )
            .operation_read_field(
                AmendMarket::reference(),
                select_field::<_, _, _, String, _, _>(
                    FinancialModel,
                    MarketObservation,
                    MarketIdentity,
                    "MarketGateField",
                ),
            )
            .operation_read_field(
                AmendMarket::reference(),
                select_field::<_, _, _, String, _, _>(
                    FinancialModel,
                    MarketObservation,
                    MarketIdentity,
                    "MarketInputField",
                ),
            )
            .operation_read_field(
                AmendMarket::reference(),
                select_field::<_, _, _, u64, _, _>(FinancialModel, MarketObservation, CurveFacts, "CurveZeroRateField"),
            )
            .operation_read_field(
                AmendMarket::reference(),
                select_field::<_, _, _, u64, _, _>(FinancialModel, MarketObservation, PriceFacts, "QuoteMidField"),
            )
            .operation_read_field(
                AmendMarket::reference(),
                select_field::<_, _, _, u64, _, _>(FinancialModel, MarketObservation, RiskFacts, "RiskValueField"),
            )
            .operation_read_field(
                AmendMarket::reference(),
                select_field::<_, _, _, u64, _, _>(
                    FinancialModel,
                    MarketObservation,
                    PortfolioFacts,
                    "PortfolioValueField",
                ),
            )
            .operation_read_field(
                AmendMarket::reference(),
                select_field::<_, _, _, String, _, _>(
                    FinancialModel,
                    MarketObservation,
                    PortfolioFacts,
                    "PortfolioDeskField",
                ),
            )
            .operation_read_field(
                AmendMarket::reference(),
                select_field::<_, _, _, u64, _, _>(
                    FinancialModel,
                    MarketObservation,
                    PortfolioFacts,
                    "PortfolioRankField",
                ),
            )
            .operation_write(
                AmendMarket::reference(),
                select_field::<_, _, _, u64, _, _>(
                    FinancialModel,
                    MarketObservation,
                    MarketIdentity,
                    "MarketRevisionField",
                ),
            )
            .operation_write(
                AmendMarket::reference(),
                select_field::<_, _, _, u64, _, _>(FinancialModel, MarketObservation, MarketIdentity, "MarketDueField"),
            )
            .operation_write(
                AmendMarket::reference(),
                select_field::<_, _, _, String, _, _>(
                    FinancialModel,
                    MarketObservation,
                    MarketIdentity,
                    "MarketLifecycleField",
                ),
            )
            .operation_write(
                AmendMarket::reference(),
                select_field::<_, _, _, String, _, _>(
                    FinancialModel,
                    MarketObservation,
                    MarketIdentity,
                    "MarketGateField",
                ),
            )
            .operation_write(
                AmendMarket::reference(),
                select_field::<_, _, _, String, _, _>(
                    FinancialModel,
                    MarketObservation,
                    MarketIdentity,
                    "MarketInputField",
                ),
            )
            .operation_write(
                AmendMarket::reference(),
                select_field::<_, _, _, u64, _, _>(FinancialModel, MarketObservation, CurveFacts, "CurveZeroRateField"),
            )
            .operation_write(
                AmendMarket::reference(),
                select_field::<_, _, _, u64, _, _>(FinancialModel, MarketObservation, PriceFacts, "QuoteMidField"),
            )
            .operation_write(
                AmendMarket::reference(),
                select_field::<_, _, _, u64, _, _>(FinancialModel, MarketObservation, RiskFacts, "RiskValueField"),
            )
            .operation_write(
                AmendMarket::reference(),
                select_field::<_, _, _, u64, _, _>(
                    FinancialModel,
                    MarketObservation,
                    PortfolioFacts,
                    "PortfolioValueField",
                ),
            )
            .operation_write(
                AmendMarket::reference(),
                select_field::<_, _, _, String, _, _>(
                    FinancialModel,
                    MarketObservation,
                    PortfolioFacts,
                    "PortfolioDeskField",
                ),
            )
            .operation_write(
                AmendMarket::reference(),
                select_field::<_, _, _, u64, _, _>(
                    FinancialModel,
                    MarketObservation,
                    PortfolioFacts,
                    "PortfolioRankField",
                ),
            )
            .application_query(financial_intent_query_definition()))
    }
}

pub struct FinancialPrincipalBinding;
impl FinancialPrincipalBinding {
    pub fn reference() -> ApplicationPrincipalBindingRef<
        FinancialHostSchema,
        Self,
        ExternalMapping,
        Principal,
        <PrincipalIdentityField as RecordSelection>::Value,
        <PrincipalIdentityField as RecordSelection>::Binding,
    > {
        ApplicationPrincipalBindingRef::from_requirements(
            "FinancialPrincipalBinding",
            ApplicationPrincipalBindingRequirements {
                mapping_identity: ApplicationPrincipalMappingIdentityRequirement::from_field(select_field::<
                    _,
                    _,
                    _,
                    <ExternalIdentityField as RecordSelection>::Value,
                    _,
                    _,
                >(
                    FinancialModel,
                    ExternalMapping,
                    ExternalIdentity,
                    "ExternalIdentityField",
                )),
                mapping_status: ApplicationPrincipalMappingStatusRequirement::from_field(select_field::<
                    _,
                    _,
                    _,
                    <MappingStatusField as RecordSelection>::Value,
                    _,
                    _,
                >(
                    FinancialModel,
                    ExternalMapping,
                    ExternalIdentity,
                    "MappingStatusField",
                )),
                target: ApplicationPrincipalTargetRequirement::from_relation(MappingTarget::reference()),
                principal_identity: ApplicationPrincipalIdentityRequirement::from_field(select_field::<
                    _,
                    _,
                    _,
                    u64,
                    _,
                    _,
                >(
                    FinancialModel,
                    Principal,
                    PrincipalFacts,
                    "PrincipalIdentityField",
                )),
            },
        )
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FinancialInput(pub String);
worth_query_portable_type!(FinancialInput => "worth.query.test.certification.financial.input.v1");
worth_query_host::facade::worth_query_structured_value_binding!(pub FinancialInputBinding for FinancialInput { identity: "worth.query.test.certification.financial.input.v1" });

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AmendMarketInput;
worth_query_portable_type!(AmendMarketInput => "worth.query.test.certification.financial.amend_input.v1");
worth_query_host::facade::worth_query_structured_value_binding!(pub AmendMarketInputBinding for AmendMarketInput { identity: "worth.query.test.certification.financial.amend_input.v1" });

worth_query_operation!(pub ExecuteFinancial for FinancialHostSchema, input FinancialInputBinding;
    writes [MarketRevisionField, MarketLifecycleField]
);

worth_query_operation!(pub AmendMarket for FinancialHostSchema, input AmendMarketInputBinding);

#[path = "schema/query.rs"]
mod query;
pub use query::*;

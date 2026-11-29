use worth_query_host::facade::declaration::application_schema::fragment::select_field;
pub use worth_query_host::facade::{declaration, domain, primary_graph};

pub use super::super::schema::*;

worth_query_host::facade::worth_query_principal_issuer!(IssuerExampleIssuer);

pub fn seed_graph(
    graph: &mut primary_graph::WorthQueryPrimaryGraphBootstrap<FinancialHostSchema>,
    principal_binding: &domain::WorthQueryInstalledPrincipalBinding<
        FinancialHostSchema,
        FinancialPrincipalBinding,
        ExternalMapping,
        Principal,
        u64,
        declaration::application_schema::U64ApplicationValueBinding,
    >,
    record_identity: &str,
    curve_rate: u64,
    quote_mid: u64,
    risk_value: u64,
) {
    graph
        .bind_principal(
            principal_binding,
            primary_graph::WorthQueryApplicationPrincipalKey::new("financial-courtroom").unwrap(),
            1_u64,
            declaration::authentication::WorthQueryExternalPrincipalIdentity::new(
                IssuerExampleIssuer,
                "financial-courtroom",
            )
            .unwrap(),
            declaration::authentication::WorthQueryPrincipalMappingStatus::Enabled,
        )
        .unwrap();
    graph
        .bind_entity(
            primary_graph::WorthQueryApplicationEntitySeed::new(
                MarketObservation::reference(),
                primary_graph::WorthQueryApplicationEntityKey::new("market-row-1").unwrap(),
            )
            .field(
                select_field::<_, _, _, String, _, _>(
                    FinancialModel,
                    MarketObservation,
                    MarketIdentity,
                    "MarketIdentityField",
                ),
                record_identity.to_string(),
            )
            .field(
                select_field::<_, _, _, u64, _, _>(
                    FinancialModel,
                    MarketObservation,
                    MarketIdentity,
                    "MarketRevisionField",
                ),
                1_u64,
            )
            .field(
                select_field::<_, _, _, u64, _, _>(
                    FinancialModel,
                    MarketObservation,
                    MarketIdentity,
                    "MarketDueField",
                ),
                10_u64,
            )
            .field(
                select_field::<_, _, _, String, _, _>(
                    FinancialModel,
                    MarketObservation,
                    MarketIdentity,
                    "MarketLifecycleField",
                ),
                "active".to_string(),
            )
            .field(
                select_field::<_, _, _, String, _, _>(
                    FinancialModel,
                    MarketObservation,
                    MarketIdentity,
                    "MarketInputField",
                ),
                risk_value.to_string(),
            )
            .field(
                select_field::<_, _, _, String, _, _>(
                    FinancialModel,
                    MarketObservation,
                    MarketIdentity,
                    "MarketGateField",
                ),
                "ready".to_string(),
            )
            .field(
                select_field::<_, _, _, String, _, _>(
                    FinancialModel,
                    MarketObservation,
                    CurveFacts,
                    "CurvePartitionField",
                ),
                "usd-rates".to_string(),
            )
            .field(
                select_field::<_, _, _, String, _, _>(
                    FinancialModel,
                    MarketObservation,
                    CurveFacts,
                    "CurveDetailField",
                ),
                "5y".to_string(),
            )
            .field(
                select_field::<_, _, _, u64, _, _>(
                    FinancialModel,
                    MarketObservation,
                    CurveFacts,
                    "CurveZeroRateField",
                ),
                curve_rate,
            )
            .field(
                select_field::<_, _, _, u64, _, _>(
                    FinancialModel,
                    MarketObservation,
                    VolatilityFacts,
                    "VolatilitySurfaceField",
                ),
                240_u64,
            )
            .field(
                select_field::<_, _, _, u64, _, _>(
                    FinancialModel,
                    MarketObservation,
                    PriceFacts,
                    "QuoteMidField",
                ),
                quote_mid,
            )
            .field(
                select_field::<_, _, _, u64, _, _>(
                    FinancialModel,
                    MarketObservation,
                    RiskFacts,
                    "RiskValueField",
                ),
                risk_value,
            )
            .field(
                select_field::<_, _, _, u64, _, _>(
                    FinancialModel,
                    MarketObservation,
                    PortfolioFacts,
                    "PortfolioValueField",
                ),
                risk_value,
            )
            .field(
                select_field::<_, _, _, String, _, _>(
                    FinancialModel,
                    MarketObservation,
                    PortfolioFacts,
                    "PortfolioDeskField",
                ),
                "rates".to_string(),
            )
            .field(
                select_field::<_, _, _, u64, _, _>(
                    FinancialModel,
                    MarketObservation,
                    PortfolioFacts,
                    "PortfolioRankField",
                ),
                1_u64,
            )
            .field(
                select_field::<_, _, _, String, _, _>(
                    FinancialModel,
                    MarketObservation,
                    AuditFacts,
                    "AuditLabelField",
                ),
                "market-audit".to_string(),
            ),
        )
        .unwrap();
    graph
        .bind_entity(
            primary_graph::WorthQueryApplicationEntitySeed::new(
                MarketObservation::reference(),
                primary_graph::WorthQueryApplicationEntityKey::new("market-row-10y").unwrap(),
            )
            .field(
                select_field::<_, _, _, String, _, _>(
                    FinancialModel,
                    MarketObservation,
                    MarketIdentity,
                    "MarketIdentityField",
                ),
                "curve-usd-rates-10y".to_string(),
            )
            .field(
                select_field::<_, _, _, u64, _, _>(
                    FinancialModel,
                    MarketObservation,
                    MarketIdentity,
                    "MarketRevisionField",
                ),
                1_u64,
            )
            .field(
                select_field::<_, _, _, u64, _, _>(
                    FinancialModel,
                    MarketObservation,
                    MarketIdentity,
                    "MarketDueField",
                ),
                10_u64,
            )
            .field(
                select_field::<_, _, _, String, _, _>(
                    FinancialModel,
                    MarketObservation,
                    MarketIdentity,
                    "MarketLifecycleField",
                ),
                "active".to_string(),
            )
            .field(
                select_field::<_, _, _, String, _, _>(
                    FinancialModel,
                    MarketObservation,
                    MarketIdentity,
                    "MarketInputField",
                ),
                risk_value.to_string(),
            )
            .field(
                select_field::<_, _, _, String, _, _>(
                    FinancialModel,
                    MarketObservation,
                    MarketIdentity,
                    "MarketGateField",
                ),
                "ready".to_string(),
            )
            .field(
                select_field::<_, _, _, String, _, _>(
                    FinancialModel,
                    MarketObservation,
                    CurveFacts,
                    "CurvePartitionField",
                ),
                "usd-rates".to_string(),
            )
            .field(
                select_field::<_, _, _, String, _, _>(
                    FinancialModel,
                    MarketObservation,
                    CurveFacts,
                    "CurveDetailField",
                ),
                "10y".to_string(),
            )
            .field(
                select_field::<_, _, _, u64, _, _>(
                    FinancialModel,
                    MarketObservation,
                    CurveFacts,
                    "CurveZeroRateField",
                ),
                curve_rate + 25,
            )
            .field(
                select_field::<_, _, _, u64, _, _>(
                    FinancialModel,
                    MarketObservation,
                    VolatilityFacts,
                    "VolatilitySurfaceField",
                ),
                260_u64,
            )
            .field(
                select_field::<_, _, _, u64, _, _>(
                    FinancialModel,
                    MarketObservation,
                    PriceFacts,
                    "QuoteMidField",
                ),
                quote_mid,
            )
            .field(
                select_field::<_, _, _, u64, _, _>(
                    FinancialModel,
                    MarketObservation,
                    RiskFacts,
                    "RiskValueField",
                ),
                risk_value,
            )
            .field(
                select_field::<_, _, _, u64, _, _>(
                    FinancialModel,
                    MarketObservation,
                    PortfolioFacts,
                    "PortfolioValueField",
                ),
                risk_value,
            )
            .field(
                select_field::<_, _, _, String, _, _>(
                    FinancialModel,
                    MarketObservation,
                    PortfolioFacts,
                    "PortfolioDeskField",
                ),
                "rates".to_string(),
            )
            .field(
                select_field::<_, _, _, u64, _, _>(
                    FinancialModel,
                    MarketObservation,
                    PortfolioFacts,
                    "PortfolioRankField",
                ),
                18_u64,
            )
            .field(
                select_field::<_, _, _, String, _, _>(
                    FinancialModel,
                    MarketObservation,
                    AuditFacts,
                    "AuditLabelField",
                ),
                "market-audit-10y".to_string(),
            ),
        )
        .unwrap();
}

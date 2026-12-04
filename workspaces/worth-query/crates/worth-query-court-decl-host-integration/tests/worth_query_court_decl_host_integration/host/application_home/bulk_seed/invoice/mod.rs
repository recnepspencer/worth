//! The release workload uses a three-field invoice linked once to a customer.
mod invoice_invariant;
mod invoice_schema;

use self::invoice_schema::*;
use super::super::fixture;
use super::cost::{assert_interactive_ceiling, resident_bytes};
use worth_query_decl::facade::{application_program::*, authentication::*};
use worth_query_host::facade::{
    application_installation::ApplicationBuildIdentity,
    domain::WorthQueryInstalledApplicationSchema,
    primary_graph::{
        WorthQueryApplicationEntityKey, WorthQueryApplicationEntitySeed,
        WorthQueryApplicationPrincipalKey, WorthQueryApplicationRelationSeed,
        WorthQueryPrimaryGraphBootstrap, WorthQueryPrimaryGraphInstallationDenial,
    },
    worth_query_application_program, WorthQueryApplicationHome, WorthQueryHomeConfig,
};
use worth_relational::facade::inspection::observe_maintenance_work;

worth_query_decl::facade::worth_query_principal_issuer!(InvoiceIssuer);
use invoice_invariant::PositiveInvoiceAmount;

worth_query_application_program! {
    pub program InvoiceProgram for InvoiceSchema {
        identity: "worth.query.invoice_seed.program.v1",
        rules: ApplicationRuleList<
            ApplicationRuleAt<
                ApplicationLocalRuleRef<InvoiceSchema, Billing, PositiveInvoiceAmount>,
                ApplicationCommitBoundary,
            >,
            ApplicationRuleLeaf,
        >,
        contribution: InvoiceContribution {
            identity: "worth.query.invoice_seed.contribution.v1",
            members: [Records, BillingPrincipal],
        },
        managed_indexes: [ByReference],
        feature: Billing => BillingDefinition / BillingRuntime {
            identity: "worth.query.invoice_seed.billing.v1",
            query(CustomerInvoicesBinding) { definition: CustomerInvoicesQuery::definition(); };
            query(FindReferenceBinding) { definition: FindReferenceQuery::definition(); };
            invariant(PositiveInvoiceAmount) {
                definition: invoice_invariant::definition();
                rule: invoice_invariant::resolve;
            };
        }
    }
}

const INVOICES_PER_CUSTOMER: usize = 512;

fn bind_invoices(
    rows: usize,
    graph: &mut WorthQueryPrimaryGraphBootstrap<InvoiceSchema>,
    schema: &WorthQueryInstalledApplicationSchema<InvoiceSchema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    let binding = schema
        .principal_binding(BillingPrincipal::reference())
        .unwrap();
    graph.bind_principal(
        &binding,
        WorthQueryApplicationPrincipalKey::new("billing").unwrap(),
        1_u64,
        WorthQueryExternalPrincipalIdentity::new(InvoiceIssuer, "billing").unwrap(),
        WorthQueryPrincipalMappingStatus::Enabled,
    )?;
    for customer in 0..rows.div_ceil(INVOICES_PER_CUSTOMER) {
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(
                Customer::reference(),
                WorthQueryApplicationEntityKey::new(format!("customer-{customer}")).unwrap(),
            )
            .field(CustomerRow::COL.customer_number, customer as u64),
        )?;
    }
    for invoice in 0..rows {
        let key = || WorthQueryApplicationEntityKey::new(format!("invoice-{invoice}")).unwrap();
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(Invoice::reference(), key())
                .field(InvoiceRow::COL.number, invoice as u64)
                .field(InvoiceRow::COL.reference_code, format!("ref-{invoice}"))
                .field(InvoiceRow::COL.cents, invoice as u64 + 1),
        )?;
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            CustomerInvoice::reference(),
            format!("billed-{invoice}"),
            WorthQueryApplicationEntityKey::new(format!(
                "customer-{}",
                invoice / INVOICES_PER_CUSTOMER
            ))
            .unwrap(),
            key(),
        ))?;
    }
    Ok(())
}

pub(super) mod cost {
    use super::*;

    fn seed_invoices(directory: bool) {
        let rows = std::env::var("WORTH_INVOICE_SEED_ROWS")
            .map(|value| value.parse::<usize>().unwrap())
            .unwrap_or(1_000_000);
        let customers = rows.div_ceil(INVOICES_PER_CUSTOMER);
        let total = 2 * rows + customers + 3;
        let config = WorthQueryHomeConfig::new(
            ApplicationBuildIdentity::parse(env!("WORTH_IMPLEMENTATION_BUILD_ID")).unwrap(),
            (BillingRuntime::new(),),
        )
        .with_initial_state_rows(total as u64)
        .with_initial_state(move |phase, graph, schema| {
            graph.initialize_managed_index::<ByReference>(phase)?;
            bind_invoices(rows, graph, schema)
        });
        let started = std::time::Instant::now();
        let (opened, observation) = observe_maintenance_work(32, || {
            if directory {
                WorthQueryApplicationHome::<InvoiceSchema, InvoiceProgram>::open_directory(
                    fixture::location(),
                    config,
                )
            } else {
                WorthQueryApplicationHome::<InvoiceSchema, InvoiceProgram>::open_memory(config)
            }
        });
        let home = opened.unwrap_or_else(|cause| {
            panic!("opening invoice seed rows={rows} directory={directory}: {cause:?}")
        });
        println!(
            "invoice seed rows={rows} directory={directory} elapsed={:?} resident_bytes={}",
            started.elapsed(),
            resident_bytes()
        );
        assert_eq!(observation.omitted_publications, 0);
        assert_eq!(
            observation
                .published_rows
                .into_iter()
                .filter(|count| *count >= rows)
                .collect::<Vec<_>>(),
            vec![total]
        );
        let graph = home.runtime().runtime();
        graph
            .installed_schema()
            .installed_managed_index::<ByReference>()
            .expect("declared reference index is installed on the serving Home");
        let publication = graph.publication();
        assert_eq!(publication.policy_entity_count(), rows + customers);
        assert_eq!(publication.policy_relation_count(), rows);
        assert_interactive_ceiling(graph);
        let retained = home
            .inspect_retained_storage()
            .expect("installed store census");
        println!(
            "authoritative_owner_bytes={}",
            retained.authoritative_owner_footprint_bytes
        );
    }

    #[test]
    fn declared_rows_fund_opening_and_keep_serving_at_the_default_ceiling() {
        let config = WorthQueryHomeConfig::new(
            ApplicationBuildIdentity::parse(env!("WORTH_IMPLEMENTATION_BUILD_ID")).unwrap(),
            (BillingRuntime::new(),),
        )
        .with_initial_state_rows(7)
        .with_initial_state(|phase, graph, schema| {
            assert_eq!(
                phase.execution_request().work_ceiling(),
                Some((1_u64 << 32) + 7 * (1_u64 << 22))
            );
            graph.initialize_managed_index::<ByReference>(phase)?;
            bind_invoices(2, graph, schema)
        });
        let home = WorthQueryApplicationHome::<InvoiceSchema, InvoiceProgram>::open_memory(config)
            .expect("two invoices open with the scoped seed allowance");
        let graph = home.runtime().runtime();
        assert_eq!(graph.publication().policy_relation_count(), 2);
        assert_interactive_ceiling(graph);
    }

    #[test]
    #[ignore = "release ceiling run"]
    fn atomic_invoice_seed_publishes_on_memory_home() {
        seed_invoices(false);
    }

    #[test]
    #[ignore = "release ceiling run"]
    fn atomic_invoice_seed_publishes_on_directory_home() {
        seed_invoices(true);
    }
}

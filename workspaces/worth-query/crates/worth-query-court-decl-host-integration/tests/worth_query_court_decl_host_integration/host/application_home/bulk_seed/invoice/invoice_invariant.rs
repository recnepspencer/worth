//! Positive invoice amounts are checked on every touched invoice.
use super::invoice_schema::{Invoice, InvoiceRow, InvoiceSchema};
use worth_query_decl::facade::application_schema::*;
use worth_query_host::facade::application_invariants::{
    WorthQueryApplicationInvariantContext, WorthQueryApplicationInvariantEntity,
    WorthQueryApplicationInvariantEntityBinding, WorthQueryApplicationInvariantError,
    WorthQueryApplicationInvariantFieldBinding, WorthQueryApplicationInvariantRule,
    WorthQueryApplicationInvariantSchemaResolver, WorthQueryApplicationInvariantScopePlanner,
    WorthQueryApplicationInvariantVerdict, WorthQueryDomainRefusal, WorthQueryDomainRefusalBinding,
};

pub struct PositiveInvoiceAmount;
impl ApplicationInvariantMarkerIdentity<InvoiceSchema> for PositiveInvoiceAmount {
    const IDENTIFIER: &'static str = "invoice-seed-positive-amount";
    const MAJOR: u16 = 1;
    const MINOR: u16 = 0;
}

pub fn definition() -> ApplicationInvariantDefinition<InvoiceSchema, PositiveInvoiceAmount> {
    let targets = || [ApplicationInvariantScopeTarget::Entity("Invoice".into())];
    ApplicationInvariantDefinition::new(
        PositiveInvoiceAmount::reference(),
        ApplicationInvariantExecutionPoint::CommitBoundary,
        RelationalInvariantWorkBudget::new(None),
        ApplicationInvariantOperationalContract::new(
            ApplicationInvariantEnforcement::BlockCommit,
            [ApplicationInvariantGroup::SchemaCompliance],
            targets(),
            targets(),
            "primary-relational-provider",
            ApplicationInvariantCostPosture::Touched,
        ),
    )
}

pub fn resolve(
    resolver: &WorthQueryApplicationInvariantSchemaResolver<'_, InvoiceSchema>,
) -> Result<Rule, String> {
    Ok(Rule {
        invoice: resolver
            .typed_entity(Invoice::reference())
            .ok_or("invoice")?,
        cents: resolver
            .typed_field(InvoiceRow::COL.cents)
            .ok_or("invoice cents")?,
    })
}

pub struct Rule {
    invoice: WorthQueryApplicationInvariantEntityBinding<InvoiceSchema, Invoice>,
    cents: WorthQueryApplicationInvariantFieldBinding<InvoiceSchema, Invoice, u64>,
}

type Error = WorthQueryApplicationInvariantError<WorthQueryDomainRefusal>;
type Touched = Vec<WorthQueryApplicationInvariantEntity<InvoiceSchema, Invoice>>;

impl WorthQueryApplicationInvariantRule<InvoiceSchema> for Rule {
    type Refusal = WorthQueryDomainRefusal;
    type RefusalBinding = WorthQueryDomainRefusalBinding;
    type Scope = Touched;

    fn prepare_scope(
        &self,
        planner: &mut WorthQueryApplicationInvariantScopePlanner<'_, '_, InvoiceSchema>,
    ) -> Result<Touched, Error> {
        let proposed = planner.proposed();
        let invoices = proposed.touched_entities_of(&self.invoice)?;
        for invoice in &invoices {
            proposed.field(&self.cents, invoice)?;
        }
        Ok(invoices)
    }

    fn evaluate(
        &self,
        context: &WorthQueryApplicationInvariantContext<'_, '_, InvoiceSchema>,
        invoices: &Touched,
    ) -> Result<WorthQueryApplicationInvariantVerdict<WorthQueryDomainRefusal>, Error> {
        let proposed = context.proposed();
        for invoice in invoices {
            if proposed.field(&self.cents, invoice)? == Some(0) {
                return Ok(WorthQueryApplicationInvariantVerdict::Violation(
                    WorthQueryDomainRefusal::new(
                        "invoice.non_positive_amount",
                        "An invoice amount must be positive.",
                    )
                    .unwrap(),
                ));
            }
        }
        Ok(WorthQueryApplicationInvariantVerdict::Pass)
    }
}

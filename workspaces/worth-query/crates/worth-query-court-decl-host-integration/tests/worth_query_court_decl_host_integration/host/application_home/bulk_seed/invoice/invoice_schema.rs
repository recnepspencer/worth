//! Billing records and the customer-scoped Source for the reference index.
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_schema::{fragment::*, *},
    authentication::*,
    worth_query_identity, worth_query_identity_namespace, worth_query_native_scalar_bindings,
    worth_query_principal_binding, worth_query_structured_value_binding, WorthManagedIndex,
    WorthQuery, WorthQueryRecord, WorthQueryRelation, WorthQueryRow, WorthQuerySchema,
};
use worth_query_host::facade::primary_graph::WorthQueryOperationBodyDenial;

const BILLING: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("worth.query.invoice_seed");

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "worth.query.invoice_seed",
    name = "billing",
    members(super::InvoiceContribution)
)]
pub struct InvoiceSchema;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(fragment, bindings = Codecs, members(Agent, Identity, Customer, Invoice))]
pub struct Records;

worth_query_native_scalar_bindings!(pub Codecs);
impl Scalar<WorthQueryExternalPrincipalIdentity> for Codecs {
    type Binding = WorthQueryExternalPrincipalIdentityBinding;
    const WRITABLE: bool = false;
}
impl Scalar<WorthQueryPrincipalMappingStatus> for Codecs {
    type Binding = WorthQueryPrincipalMappingStatusBinding;
}

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(entity, aspects(AgentFacts), reference(InvoiceSchema, Records))]
pub struct Agent;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(IdentityFacts),
    relations(MapsToAgent),
    reference(InvoiceSchema, Records)
)]
pub struct Identity;

#[derive(WorthQueryRelation)]
#[worth_query(to = Agent, from = Identity, reference(InvoiceSchema, Records))]
pub struct MapsToAgent;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(CustomerFacts),
    relations(CustomerInvoice),
    reference(InvoiceSchema, Records)
)]
pub struct Customer;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(entity, aspects(InvoiceFacts), reference(InvoiceSchema, Records))]
pub struct Invoice;

#[derive(WorthQueryRelation)]
#[worth_query(to = Invoice, from = Customer, reference(InvoiceSchema, Records))]
pub struct CustomerInvoice;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = AgentFacts, fragment = Records, entity = Agent)]
pub struct AgentRow {
    #[worth_query(equality, read_only)]
    pub agent_number: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = IdentityFacts, fragment = Records, entity = Identity)]
pub struct IdentityRow {
    #[worth_query(equality)]
    pub external_identity: WorthQueryExternalPrincipalIdentity,
    #[worth_query(equality)]
    pub status: WorthQueryPrincipalMappingStatus,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = CustomerFacts, fragment = Records, entity = Customer)]
pub struct CustomerRow {
    #[worth_query(equality, unique, read_only)]
    pub customer_number: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = InvoiceFacts, fragment = Records, entity = Invoice)]
pub struct InvoiceRow {
    #[worth_query(equality, unique, read_only)]
    pub number: u64,
    pub reference_code: String,
    pub cents: u64,
}

worth_query_structured_value_binding!(pub BodyDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(BILLING, denial)
});

worth_query_principal_binding! {
    pub BillingPrincipal in InvoiceSchema, mapping Identity => Agent {
        identity: IdentityRow::COL.external_identity,
        status: IdentityRow::COL.status,
        target: MapsToAgent,
        principal: AgentRow::COL.agent_number,
    }
    context pub Desktop {
        idempotency: u64 = worth_query_identity!(BILLING, idempotency),
        denial: BodyDenial,
    }
}

#[derive(Clone, Debug, WorthQueryRow)]
#[worth_query(schema = InvoiceSchema, root = Invoice, namespace = BILLING, member)]
pub struct InvoiceView {
    #[worth_query(field = InvoiceRow::COL.reference_code)]
    pub reference_code: String,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = InvoiceSchema, context = Desktop, namespace = BILLING, member,
    result = InvoiceView, public = true, root = Invoice, scope = CustomerRow::COL.customer_number,
    root_path(CustomerInvoice), limits = 512,
)]
pub struct CustomerInvoices {
    #[worth_query(scope)]
    pub customer: u64,
}

#[derive(WorthManagedIndex)]
#[worth_index(
    schema = InvoiceSchema, record = Invoice, source = CustomerInvoicesBinding, probe = String,
    kind = text_prefix(InvoiceView::reference_code()), namespace = "worth.query.invoice_seed.reference",
    version = 1,
)]
pub struct ByReference;

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = InvoiceSchema, context = Desktop, namespace = BILLING, member,
    scope = CustomerRow::COL.customer_number, public = true, managed_index = ByReference, limits = 512,
)]
pub struct FindReference {
    #[worth_query(scope)]
    pub customer: u64,
    #[worth_query(probe)]
    pub prefix: String,
}

use super::*;

pub const HOME: HomeId = HomeId::from_bytes([61; 16]);
pub const FORK: HomeId = HomeId::from_bytes([62; 16]);
pub const SCOPE: ScopeKey = ScopeKey::__from_raw_storage(4);
pub const START: i64 = 1_700_000_000_000_000;
/// The provider's body limit, small so a simulator can exceed it cheaply.
pub const MAX_BODY: usize = 1024;
pub const WINDOW: i64 = 300_000_000;
pub const INVOICES: u64 = 3;
/// The ledger's invoices, numbered apart from the billing provider's.
pub const LEDGER_INVOICES: std::ops::RangeInclusive<u64> = 101..=102;
/// Two intakes open at most; each lands on the lead's word.
pub const INTAKE: StagingPolicy = StagingPolicy {
    branch_prefix: "intake/ledger",
    max_open_branches: 2,
    require_quorum: false,
};

#[derive(WorthEntity)]
#[worth(name = "till.payment")]
pub struct Payment {
    pub invoice: u64,
    pub seq: u64,
}

#[derive(WorthQuery)]
#[worth(name = "till.payments", from = Payment, ability = Read, order_by(seq))]
pub struct Payments;

#[worth_query_host::action(
    name = "till.record_payment",
    writes(Payment, WebhookInbox, ExternalCursor, WebhookReply)
)]
pub fn record_payment(
    d: &mut Draft<'_, Till, RecordPayment>,
    delivery: worth_jobs::WebhookDelivery,
) -> Result<worth_jobs::InboxKey, worth_jobs::Error> {
    worth_jobs::admit_direct::<Billing>(d, delivery)
}

#[worth_query_host::action(
    name = "till.record_payment_staged",
    basis = reviewed,
    writes(Payment, WebhookInbox, ExternalCursor, WebhookReply)
)]
pub fn stage_record_payment(
    d: &mut Draft<'_, Till, StageRecordPayment>,
    delivery: worth_jobs::WebhookDelivery,
) -> Result<worth_jobs::InboxKey, worth_jobs::Error> {
    worth_jobs::admit_staged::<Ledger>(d, delivery)
}

#[worth_query_host::action(name = "till.notify", writes(Payment), effect = external)]
pub fn notify(d: &mut Draft<'_, Till, Notify>, order: u64) -> Result<(), worth_query_host::Error> {
    d.send(&Notice { order })?;
    Ok(())
}

worth_program! {
    pub struct Till;
    name: "till",
    version: 1,


    declare: [Payment, RecordPayment, StageRecordPayment, Notify, AppendWebhook, WebhookInbox, ExternalCursor, WebhookReply, Payments, InboxDelivery<Billing>, InboxDelivery<Ledger>, Notice],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "till.invoice_paid")]
pub struct InvoicePaid {
    pub invoice: u64,
    pub seq: u64,
}

pub struct Billing;

impl WorthWebhook for Billing {
    const PROVIDER: &'static str = "billing";
    const DESTINATION: u64 = 0x5449_4c01;
    const OPERATION: u64 = 1;
    const PURPOSE: PurposeId = PurposeId::new(21);
    const ADMISSION: AdmissionMode = AdmissionMode::Direct;
    const ORDER: OutOfOrderPolicy = OutOfOrderPolicy::IgnoreStale;
    type Program = Till;
    type Event = InvoicePaid;
    type Admit = RecordPayment;

    fn action(delivery: worth_jobs::WebhookDelivery) -> Self::Admit {
        RecordPayment { delivery }
    }

    fn version(event: &InvoicePaid) -> ExternalVersion {
        ExternalVersion {
            subject: event.invoice.to_le_bytes().to_vec(),
            seq: event.seq,
        }
    }

    fn admit(draft: &mut Draft<'_, Till, RecordPayment>, event: &InvoicePaid) -> Result<(), Error> {
        record(draft, event)
    }
}

/// A ledger whose payments are quarantined, signed under its own secret.
pub struct Ledger;

impl WorthWebhook for Ledger {
    const PROVIDER: &'static str = "ledger";
    const DESTINATION: u64 = 0x5449_4c03;
    const OPERATION: u64 = 1;
    const PURPOSE: PurposeId = PurposeId::new(21);
    const ADMISSION: AdmissionMode = AdmissionMode::StagingBranch(INTAKE);
    const ORDER: OutOfOrderPolicy = OutOfOrderPolicy::IgnoreStale;
    type Program = Till;
    type Event = InvoicePaid;
    type Admit = StageRecordPayment;

    fn action(delivery: worth_jobs::WebhookDelivery) -> Self::Admit {
        StageRecordPayment { delivery }
    }

    fn version(event: &InvoicePaid) -> ExternalVersion {
        Billing::version(event)
    }

    fn admit(
        draft: &mut Draft<'_, Till, StageRecordPayment>,
        event: &InvoicePaid,
    ) -> Result<(), Error> {
        record(draft, event)
    }
}

/// The ledger's signing secret; it never rotates.
pub const LEDGER_SECRET: &[u8] = b"whsec-ledger-0123456789abcdef";

/// A notice the home sends out signed; an environment fork never does.
#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "till.receipt_notice")]
pub struct Notice {
    pub order: u64,
}

impl ::worth_query_decl::__macro::WorthDeclaration for Notice {
    type Kind = ::worth_query_decl::lowering::Effect;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Effect(
            ::worth_query_decl::lowering::EffectDecl::of::<Self>(),
        );
}
impl WorthEffect for Notice {
    const DESTINATION: u64 = 0x5449_4c02;
    const OPERATION: u64 = 1;
}

pub fn record<A: worth_query_decl::lowering::Writes<Payment>>(
    d: &mut Draft<'_, Till, A>,
    event: &InvoicePaid,
) -> Result<(), Error> {
    d.in_scope(SCOPE).insert(Payment {
        invoice: event.invoice,
        seq: event.seq,
    })?;
    Ok(())
}

pub fn config(id: HomeId, clock: &Arc<ManualClock>) -> HomeConfig {
    HomeConfig::new(id, clock.clone(), CursorKey::new([8; 32])).birth_key(crate::suite::birth_key())
}

pub fn binding<'a>(scope: &'a KmsScope, field: &'static str) -> SecretBinding<'a> {
    SecretBinding {
        home: HOME,
        entity: EntityId::from_le_bytes([0; 16]),
        aspect: "till.webhook_secret",
        field,
        scope,
    }
}

/// The provider's signing secret of rotation `generation`.
pub fn secret(generation: usize) -> Vec<u8> {
    format!("whsec-generation-{generation:04}-0123456789").into_bytes()
}

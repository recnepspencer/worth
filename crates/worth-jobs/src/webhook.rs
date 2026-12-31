//! The typed contract of one webhook provider: how its events decode,
//! where each stands in the provider's order, which outbound effect a
//! reply confirms, and which declared installed action admits it, for which
//! purpose.
use std::marker::PhantomData;

use worth_query_decl::lowering::{
    Action, Declares, ProgramScope, Record, WorthAction, WorthEffect, Writes,
};
use worth_query_decl::{PurposeId, WorthBinaryValue, WorthProgram};
use worth_query_host::{Draft, InstalledAction};
use worth_value::{ColumnReader, ColumnWriter, TypeFingerprint};

use crate::inbox::{
    AppendWebhook, Correlation, ExternalCursor, InboxKey, WebhookAdmitOutput, WebhookDelivery,
    WebhookInbox, WebhookReply,
};
use crate::{AdmissionMode, Error};

/// One provider's webhooks, admitted through the durable inbox.
///
/// Each delivery's admission is an ordinary effect on lane
/// `(DESTINATION, OPERATION)`, so the program lists
/// `InboxDelivery<Self>` in its `effects`. `Admit` is a declared installed
/// action (`#[worth_query_host::action]`) with
/// `writes(..., worth_jobs::WebhookInbox, worth_jobs::ExternalCursor,
/// worth_jobs::WebhookReply)` whose body calls
/// [`admit_direct::<Self>`](crate::admit_direct) (or
/// [`admit_staged::<Self>`](crate::admit_staged) for `basis = reviewed`).
// v2-guard: law-trait
pub trait WorthWebhook: 'static {
    /// The program this provider admits events into.
    type Program: ProgramScope;
    /// The provider's name, which also names its route.
    const PROVIDER: &'static str;
    const DESTINATION: u64;
    const OPERATION: u64;
    const PURPOSE: PurposeId;
    const ADMISSION: AdmissionMode;
    /// What a delivery older than its subject's cursor does.
    const ORDER: OutOfOrderPolicy;
    /// A verified body, decoded within the provider's budget.
    type Event: WorthBinaryValue + Send + 'static;
    /// The declared installed action that admits an event.
    /// Direct admission uses the default basis. Staged admission declares
    /// `basis = reviewed` to publish only on the intake's fork head.
    type Admit: InstalledAction<Self::Program, Output = WebhookAdmitOutput, Refusal = Error>
        + WorthAction<Basis: crate::basis::AdmissionBasis<Self::Program, Self::Admit>>
        + Writes<WebhookInbox>
        + Writes<ExternalCursor>
        + Writes<WebhookReply>;

    /// Wrap a platform-constructed [`WebhookDelivery`] into this provider's
    /// installed admit action input.
    fn action(delivery: WebhookDelivery) -> Self::Admit;

    /// The subject `event` mirrors and its place in the provider's order.
    fn version(event: &Self::Event) -> ExternalVersion;

    /// The outbound effect `event` replies to, if it is a reply.
    fn correlation(event: &Self::Event) -> Option<Correlation> {
        let _ = event;
        None
    }

    /// Pure domain admission of one verified, ordered event.
    fn admit(
        draft: &mut Draft<'_, Self::Program, Self::Admit>,
        event: &Self::Event,
    ) -> Result<(), Error>;
}

/// Where one event stands in its provider's order: deliveries for one
/// subject are admitted only in increasing `seq`.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExternalVersion {
    pub subject: Vec<u8>,
    pub seq: u64,
}

/// What a delivery whose `seq` is at or below its subject's cursor does.
/// Either way it is marked superseded and domain state is left alone.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OutOfOrderPolicy {
    /// Nothing more.
    IgnoreStale,
    /// The mount's reconcile hook is handed the stale event and the
    /// sequence its subject had reached, after the superseding commit,
    /// to fetch the provider's present state.
    ReconcileFromProvider,
}

/// The admission owed for one delivery: an ordinary effect the ingress
/// commit sends with the inbox entry, which the home's worker dispatches.
pub struct InboxDelivery<H: WorthWebhook> {
    inbox: [u8; 32],
    kind: PhantomData<fn() -> H>,
}

impl<H: WorthWebhook> InboxDelivery<H> {
    pub(crate) fn key(&self) -> InboxKey {
        InboxKey::from_bytes(self.inbox)
    }
}

const INBOX_DELIVERY_FINGERPRINT: TypeFingerprint =
    TypeFingerprint::__derived_new("worth.jobs.inbox_delivery", 1)
        .__derived_field("inbox", <[u8; 32]>::FINGERPRINT);

struct InboxDeliveryWire([u8; 32]);

impl WorthBinaryValue for InboxDeliveryWire {
    const FINGERPRINT: TypeFingerprint = INBOX_DELIVERY_FINGERPRINT;
    const MIN_WIRE_BYTES: usize = <[u8; 32]>::MIN_WIRE_BYTES;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), worth_value::Error> {
        out.write(&self.0)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, worth_value::Error> {
        Ok(Self(input.read()?))
    }
}

pub(crate) fn encode_inbox_delivery(inbox: [u8; 32]) -> Result<worth_query_host::RawBytes, Error> {
    let encoded = worth_query_ops::encode_column(&InboxDeliveryWire(inbox))?;
    Ok(worth_query_host::RawBytes::try_new(encoded.into_vec())?)
}

impl<H: WorthWebhook> WorthBinaryValue for InboxDelivery<H> {
    const FINGERPRINT: TypeFingerprint = INBOX_DELIVERY_FINGERPRINT;
    const MIN_WIRE_BYTES: usize = <[u8; 32]>::MIN_WIRE_BYTES;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), worth_value::Error> {
        out.write(&self.inbox)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, worth_value::Error> {
        Ok(Self {
            inbox: input.read()?,
            kind: PhantomData,
        })
    }
}

impl<H: WorthWebhook> WorthEffect for InboxDelivery<H> {
    const DESTINATION: u64 = H::DESTINATION;
    const OPERATION: u64 = H::OPERATION;
}

impl<H: WorthWebhook> worth_query_decl::__macro::WorthDeclaration for InboxDelivery<H> {
    type Kind = worth_query_decl::lowering::Effect;
    type Binding = worth_query_decl::__macro::ManualBound;
    const ENTRY: worth_query_decl::__macro::ProgramEntry =
        worth_query_decl::__macro::ProgramEntry::Effect(
            worth_query_decl::lowering::EffectDecl::of_effect::<Self>(),
        );
}

/// A program that keeps a webhook inbox.
#[diagnostic::on_unimplemented(
    message = "`{Self}` does not keep a webhook inbox",
    note = "list `worth_jobs::WebhookInbox`, `worth_jobs::ExternalCursor` and `worth_jobs::WebhookReply` among the program's records and `worth_jobs::AppendWebhook` among its actions"
)]
// v2-guard: law-trait
pub trait WebhookProgram:
    WorthProgram
    + Declares<Record, WebhookInbox>
    + Declares<Record, ExternalCursor>
    + Declares<Record, WebhookReply>
    + Declares<Action, AppendWebhook>
    + Send
    + Sync
    + 'static
{
}

impl<P> WebhookProgram for P where
    P: WorthProgram
        + Declares<Record, WebhookInbox>
        + Declares<Record, ExternalCursor>
        + Declares<Record, WebhookReply>
        + Declares<Action, AppendWebhook>
        + Send
        + Sync
        + 'static
{
}

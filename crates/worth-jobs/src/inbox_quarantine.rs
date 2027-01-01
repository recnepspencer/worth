//! Quarantined admission of a staged provider's event, in two commits,
//! since a fork may change no home record.
use worth_query_decl::lowering::{Action, Declares, WorthAction};
use worth_query_host::{BranchId, Draft, GrantTarget};
use worth_value::{decode_admitted, DecodeBudget};

use crate::admission::{Landed, Reads};
use crate::inbox::{
    cursor_key, decode_entity, Correlation, ExternalCursor, InboxKey, InboxStatus, WebhookDelivery,
    WebhookInbox,
};
use crate::ingress::{Mount, EVENT_DEPTH, EVENT_ITEMS};
use crate::intake_records::hex;
use crate::staging::{Intake, IntakeWrite};
use crate::webhook::{WebhookProgram, WorthWebhook};
use crate::wire::ProviderId;
use crate::{AppendWebhook, Error, StagingPolicy};

/// Execute a staged (`Reviewed`) webhook delivery on its intake branch inside
/// provider `H`'s installed `#[worth_query_host::action(..., basis = reviewed)]`
/// function.
pub fn admit_staged<H>(
    d: &mut Draft<'_, H::Program, H::Admit>,
    delivery: WebhookDelivery,
) -> Result<InboxKey, Error>
where
    H: WorthWebhook,
    H::Program: WebhookProgram,
{
    if delivery.provider.as_str() != H::PROVIDER {
        return Err(Error::Corrupt);
    }
    let key = InboxKey::from_bytes(
        delivery
            .inbox
            .as_bytes()
            .try_into()
            .map_err(|_| Error::Corrupt)?,
    );
    let inbox = d
        .record::<WebhookInbox>(&delivery.inbox)?
        .ok_or(Error::UnknownWebhook)?;
    if inbox.provider() != H::PROVIDER {
        return Err(Error::Corrupt);
    }
    if !inbox.is_accepted() {
        return Ok(key);
    }
    let max_body = usize::try_from(delivery.max_body_bytes).map_err(|_| Error::Corrupt)?;
    let budget = DecodeBudget::new(max_body, EVENT_DEPTH, EVENT_ITEMS);
    let event = decode_admitted::<H::Event>(inbox.body(), budget).map_err(|_| Error::Corrupt)?;
    let provider = ProviderId::new(H::PROVIDER)?;
    let version = H::version(&event);
    let (_, cursor_at) = cursor_key(provider, &version.subject)?;
    let seen = d
        .record::<ExternalCursor>(&cursor_at)?
        .map(|c| c.last_seq());
    if seen.is_some_and(|seen| version.seq <= seen) {
        return Ok(key);
    }
    let agent = decode_entity(&delivery.intake_agent.ok_or(Error::Corrupt)?)?;
    let branch = BranchId::new(delivery.intake_branch.ok_or(Error::Corrupt)?);
    let grant = decode_entity(&delivery.intake_grant.ok_or(Error::Corrupt)?)?;
    d.require(worth_query_host::Precondition::GrantStands {
        subject: agent,
        target: GrantTarget::Branch(branch),
        grant,
        purpose: Some(H::PURPOSE),
    })?;
    H::admit(d, &event)?;
    Ok(key)
}

impl<P, H, V> Mount<P, H, V>
where
    P: WebhookProgram + Declares<Action, H::Admit>,
    H: WorthWebhook<Program = P>,
{
    /// Lands `event`, under `key`, on its intake under `policy`, then
    /// settles its entry on `MAIN`.
    pub(crate) fn quarantine(
        &self,
        policy: StagingPolicy,
        key: InboxKey,
        event: &H::Event,
        digest: [u8; 32],
        reply: Option<Correlation>,
    ) -> Result<Landed, Error> {
        self.intakes
            .require_quarantined(policy, self.integration, worth_query_host::MAIN)?;
        let name = policy.intake_name(&hex(&key.to_bytes()));
        let intake = self
            .intakes
            .intake(policy, self.integration, worth_query_host::MAIN, name)?;
        let reads = self.reads(key, event)?;
        let landed = match self.stage(&reads, digest, &intake) {
            Ok(IntakeWrite::Busy) => return Err(worth_query_host::Error::contended(1).into()),
            Ok(IntakeWrite::Settled) => self.record(&reads, reply, &intake),
            Err(error) => Err(error),
        };
        let at = (intake.name(), intake.branch);
        match &landed {
            Ok((InboxStatus::Quarantined { branch_id }, _)) if *branch_id == intake.branch => {
                self.intakes.seal(at)?;
            }
            _ => self.intakes.discard(policy, at)?,
        }
        landed
    }

    /// Seals the intake the delivery under `key` ended quarantined on, as
    /// its admission did unless a crash cut it short; answers `status`.
    pub(crate) fn resealed(
        &self,
        key: InboxKey,
        status: InboxStatus,
    ) -> Result<InboxStatus, Error> {
        if let (Some(policy), InboxStatus::Quarantined { branch_id }) = (self.staging, status) {
            let name = policy.intake_name(&hex(&key.to_bytes()));
            self.intakes.seal((&name, branch_id))?;
        }
        Ok(status)
    }

    /// The intake commit, at the intake's fork head; nothing when an
    /// earlier call's landed there already, or the delivery is not owed.
    fn stage(
        &self,
        reads: &Reads,
        digest: [u8; 32],
        intake: &Intake,
    ) -> Result<IntakeWrite, Error> {
        let session = self
            .home
            .session(self.integration)?
            .with_purpose(Some(H::PURPOSE));
        session.branches().switch(intake.branch)?;
        self.intakes.at_fork_head(intake, &session, |expected| {
            let delivery = WebhookDelivery::staged(
                reads.key,
                self.provider,
                self.max_body,
                intake.agent,
                intake.branch,
                intake.grant,
            )?;
            <<H::Admit as WorthAction>::Basis as crate::basis::AdmissionBasis<P, H::Admit>>::stage(
                &session,
                expected,
                reads.key.to_bytes(),
                digest,
                H::action(delivery),
            )
        })
    }

    /// The commit on `MAIN`, as the ingress, that settles the entry: on
    /// `intake` once the integration principal stands, and its grant there.
    fn record(
        &self,
        reads: &Reads,
        reply: Option<Correlation>,
        intake: &Intake,
    ) -> Result<Landed, Error> {
        let session = self.home.session(self.ingress)?;
        let action = AppendWebhook::record_quarantined_parts(
            (reads.key, reads.cursor, reads.seq),
            reply,
            self.integration,
            (intake.agent, intake.branch, intake.grant),
            H::PURPOSE,
        )?;
        session.execute_checked(
            &session
                .plan(action)
                .map_err(worth_query_host::Error::from)?,
            None,
            |_| Ok::<(), Error>(()),
        )?;
        self.landed(reads.key)
    }
}

//! Quarantined admission of a staged provider's event, in two commits,
//! since a fork may change no home record. The first runs on the intake
//! branch the delivery names, as the integration principal for the
//! provider's purpose, only at the intake's fork head: while the entry is
//! owed and above its subject's cursor, and the principal's grant on the
//! intake stands, it writes the event's rows there. The second, on `MAIN`
//! as the ingress, reads the entry and cursor again: a delivery settled
//! meanwhile lands nothing, one a higher sequence overtook is superseded,
//! and otherwise, with the integration principal active and its intake
//! grant standing, it advances the cursor, records a reply against the
//! outbound webhook it answers and marks the entry quarantined on the
//! intake, all at once. A reply quarantined so confirms its outbound
//! webhook, which its sender plainly received; the cursor counts the event
//! seen whether its intake later lands or is rejected. A retry after a
//! crash between the commits finds the intake ahead of its fork and goes
//! straight to the second, so the event is written once; an intake its
//! entry does not end quarantined on is retired. A crash after the record
//! but before the intake was sealed is sealed by the next admission or
//! reconciliation of the delivery, which finds it quarantined.
use worth_query_decl::lowering::{Action, Declares, WorthAction, Writes};
use worth_query_host::{GrantTarget, Run};

use crate::admission::{book, opened, supersede, Landed, Opened, Reads};
use crate::inbox::{
    Correlation, ExternalCursor, InboxKey, InboxStatus, WebhookInbox, WebhookReply,
};
use crate::ingress::Mount;
use crate::intake_records::hex;
use crate::staging::{Intake, IntakeWrite};
use crate::webhook::{WebhookProgram, WorthWebhook};
use crate::{AppendWebhook, Error, StagingPolicy};

impl<P, H, V> Mount<P, H, V>
where
    P: WebhookProgram + Declares<Action, H::Admit>,
    H: WorthWebhook,
    H::Admit: Writes<WebhookInbox> + Writes<ExternalCursor> + Writes<WebhookReply>,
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
        let landed = match self.stage(&reads, event, digest, &intake) {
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
        event: &H::Event,
        digest: [u8; 32],
        intake: &Intake,
    ) -> Result<IntakeWrite, Error> {
        let session = self
            .home
            .session(self.integration)?
            .with_purpose(Some(H::PURPOSE));
        session.branches().switch(intake.branch)?;
        let on = GrantTarget::Branch(intake.branch);
        self.intakes.at_fork_head(intake, &session, |expected| {
            <<H::Admit as WorthAction>::Basis as crate::basis::AdmissionBasis<H::Admit>>::stage(
                &session,
                expected,
                reads.key.to_bytes(),
                digest,
                |d| {
                    if let Opened::Owed(_) = opened(d, reads)? {
                        d.require(worth_query_host::Precondition::GrantStands {
                            subject: intake.agent,
                            target: on,
                            grant: intake.grant,
                            purpose: Some(H::PURPOSE),
                        })?;
                        (self.admit)(d, event)?;
                    }
                    Ok(())
                },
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
        let on = GrantTarget::Branch(intake.branch);
        let acted = session.try_act::<_, _, Error>(
            Run::fresh(self.ingress, AppendWebhook {}),
            |d, _| match opened(d, reads)? {
                Opened::Owed(inbox) => {
                    d.require(worth_query_host::Precondition::PrincipalActive(
                        self.integration,
                    ))?;
                    d.require(worth_query_host::Precondition::GrantStands {
                        subject: intake.agent,
                        target: on,
                        grant: intake.grant,
                        purpose: Some(H::PURPOSE),
                    })?;
                    book(d, inbox, (reads, reply), Some(intake.branch))
                }
                Opened::Stale(inbox, seen) => supersede(d, inbox, seen),
                Opened::Settled(status) => Ok((status, None)),
            },
        )?;
        Ok(acted.executed()?.0)
    }
}

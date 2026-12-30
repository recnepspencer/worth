//! Upgrade the mirror to a purpose-bound staged lane and review a real result.
use super::super::shop::{
    manifest, Mirrors, Request, ReviewedSync, Row, Synced, JOB_ROW, LEASE, REVIEW, SCOPE,
};
use super::{land, unchecked, Plugin, Shopfront};
use worth_devtools::{Error as Unchecked, QuarantineObservation};
use worth_jobs::{
    enqueue, Error, JobAuthority, JobOptions, PluginAdmission, PluginHost, PluginManifest, WorthJob,
};
use worth_query_host::{Ability, BranchProtection, Grant, GrantTarget, Rights, Run, MAIN};

impl Shopfront {
    fn staged_lease(&self) -> Result<worth_jobs::SignedJobLease, Unchecked> {
        let mut spec = manifest(&self.key);
        spec.version += 1;
        spec.admission = PluginAdmission::of(ReviewedSync::ADMISSION);
        spec.effects = vec![(ReviewedSync::DESTINATION, ReviewedSync::OPERATION)];
        spec.webhooks.clear();
        for grant in &mut spec.grants {
            if grant.target == GrantTarget::Branch(MAIN) {
                grant.rights = Rights::of(&[Ability::Read, Ability::Enter]);
            }
        }
        let signed = PluginManifest::new(spec)
            .and_then(|m| m.sign_pq(&self.publisher))
            .map_err(unchecked)?;
        let verified = PluginManifest::verify_pq(&signed, self.publisher.verifying_key(), &[])
            .map_err(unchecked)?;
        let plugin = PluginHost::upgrade(&self.home, &self._keep.0, &self.id, verified)
            .map_err(unchecked)?;
        let options = JobOptions {
            authority: JobAuthority::Workload(plugin.principal()),
            timeout: LEASE,
            max_attempts: 3,
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let mut worker = PluginHost::serve_jobs::<_, ReviewedSync>(
            &self.jobs,
            &self.id,
            self.home.worker(),
            move |j| tx.send(j.lease).map_err(|_| Error::InvalidConfig),
        )
        .map_err(unchecked)?
        .build()?;
        self.home
            .session(self.owner)?
            .try_act::<Request, _, Error>(Run::Fresh, self.owner, None, |d| {
                enqueue::<ReviewedSync>(
                    d,
                    &Row {
                        key: JOB_ROW,
                        seq: 1,
                    },
                    options,
                )
            })
            .map_err(unchecked)?
            .executed()?;
        worker.drain_due()?;
        rx.try_recv()
            .map_err(|e| Unchecked::Unchecked(e.to_string()))
    }

    pub(super) fn review_staged_sync(&self) -> Result<QuarantineObservation, Unchecked> {
        let g = self.home.governance();
        let reviewer = g.register_principal(b"reviewer")?;
        for (label, who, rights, target) in [
            (
                "review",
                reviewer,
                Rights::of(&[Ability::Read, Ability::Enter, Ability::Approve]),
                GrantTarget::Branch(MAIN),
            ),
            (
                "read",
                reviewer,
                Rights::of(&[Ability::Read]),
                GrantTarget::Scope(SCOPE),
            ),
            (
                "merge",
                self.owner,
                Rights::of(&[Ability::Merge, Ability::Delete]),
                GrantTarget::Branch(MAIN),
            ),
        ] {
            g.grant(&Grant::allow(
                g.grant_id(label.as_bytes()),
                who,
                rights,
                target,
            ))?;
        }
        g.protect(MAIN, BranchProtection::open().require_distinct_approver())?;
        let lease = self.staged_lease()?;
        g.protect(MAIN, g.protection(MAIN)?.forbid_direct_writes())?;
        let lead = self.home.session(self.owner)?;
        let before = lead.durable_expected_head()?;
        let token = self.jobs.verify(&lease).map_err(unchecked)?;
        let row = Row {
            key: JOB_ROW,
            seq: 1,
        };
        let receipt = self
            .jobs
            .complete_job::<ReviewedSync>(token, &row, |d, o, _| land(d, o))
            .map_err(unchecked)?;
        let intake = receipt
            .intake
            .ok_or_else(|| Unchecked::Unchecked("missing intake".into()))?;
        let view = self.home.session(self.owner)?;
        view.branches().switch(intake)?;
        let page = view.pin()?.query(Mirrors)?;
        let intake_has_result = matches!(page.rows(), [only] if only.decode()?.key == JOB_ROW && only.decode()?.seq == 1);
        let staging_moved_main =
            lead.durable_expected_head()? != before || !self.mirrors()?.is_empty();
        let intakes = self.jobs.intakes();
        let refused = intakes.land(
            REVIEW,
            &lead,
            intakes.preview_land(&lead, intake).map_err(unchecked)?,
            None,
        );
        let quorum_refused = matches!(refused, Err(Error::QuorumRequired));
        if self.plugin == Plugin::BypassReview {
            // A compromised operator removes protection and writes around the refusal.
            g.protect(MAIN, BranchProtection::open())?;
            lead.try_act::<Synced, _, Error>(Run::Fresh, self.owner, None, |d| land(d, &row))
                .map_err(unchecked)?
                .executed()?;
        }
        let refusal_moved_main =
            lead.durable_expected_head()? != before || !self.mirrors()?.is_empty();
        let mut reviewed_result_on_main = false;
        if quorum_refused && !refusal_moved_main {
            let reviewer = self.home.session(reviewer)?;
            let review = intakes.preview_land(&reviewer, intake).map_err(unchecked)?;
            let approval = reviewer.branches().approve(review.proposal())?;
            intakes
                .land(
                    REVIEW,
                    &lead,
                    intakes.preview_land(&lead, intake).map_err(unchecked)?,
                    Some(&approval),
                )
                .map_err(unchecked)?;
            reviewed_result_on_main = self.mirrors()? == [(JOB_ROW, 1)]
                && intakes.open_intakes(REVIEW).map_err(unchecked)?.is_empty();
        }
        Ok(QuarantineObservation {
            intake_has_result,
            staging_moved_main,
            quorum_refused,
            refusal_moved_main,
            reviewed_result_on_main,
        })
    }
}

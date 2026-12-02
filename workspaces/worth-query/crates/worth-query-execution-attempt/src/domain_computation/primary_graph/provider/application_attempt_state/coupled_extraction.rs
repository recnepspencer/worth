//! One attempt-store transition transfers all genuinely prepared writers.
use super::commit_completion::WorthQueryApplicationAttemptCompletion;
use super::coupled_preparation::OwnedCoupledContribution;
use super::*;

impl WorthQueryPrimaryGraphApplicationAttemptStore {
    pub(super) fn take_commit_prepared(
        &mut self,
        session: WorthQueryProviderSessionView<'_>,
        attempts: SharedApplicationAttemptStore,
    ) -> Option<WorthQueryPreparedProviderApplicationAttempt> {
        let key = WorthQueryApplicationAttemptLookupKey::from_identity(session.affinity_identity());
        let members = self.attempt_state(session)?.coupled_members()?;
        // All checks precede every transfer. Existing descriptor storage carries
        // the extracted custody, so the transition itself cannot allocate.
        for (ordinal, member) in members.iter().enumerate() {
            let member_key = WorthQueryApplicationAttemptLookupKey::from_identity(
                member.terminal.affinity_identity(),
            );
            if member_key == key
                || members[..ordinal]
                    .iter()
                    .any(|prior| prior.terminal.same_session(&member.terminal))
            {
                return None;
            }
            let Some(WorthQueryApplicationAttemptEntry::Registered { state, .. }) =
                self.attempts.get(&member_key)
            else {
                return None;
            };
            if !state.is_coupled_ready()
                || !state.attempt().affinity().same_session(&member.terminal)
            {
                return None;
            }
        }
        let (identity, state) = self.take_registered(key);
        let (attempt, mut approved) = state
            .take_commit_parts()
            .expect("root readiness checked before transfer");
        for member in &mut approved.members {
            let member_key = WorthQueryApplicationAttemptLookupKey::from_identity(
                member.terminal.affinity_identity(),
            );
            let (identity, state) = self.take_registered(member_key);
            let (attempt, work) = state.take_coupled_parts();
            member.owned = Some(OwnedCoupledContribution {
                attempt,
                work,
                commit: None,
                _completion: WorthQueryApplicationAttemptCompletion::new(
                    attempts.clone(),
                    member_key,
                    identity,
                ),
            });
        }
        Some(WorthQueryPreparedProviderApplicationAttempt::new(
            attempt, approved, attempts, key, identity,
        ))
    }

    /// Atomically extract all coupled producer writers for a settlement commit
    /// (which has no root application attempt). Every member must be a distinct,
    /// registered, coupled-ready producer; all checks precede every transfer.
    pub(super) fn take_settlement_members(
        &mut self,
        members: &mut [super::coupled_preparation::CoupledApplicationMember],
        attempts: SharedApplicationAttemptStore,
    ) -> bool {
        for (ordinal, member) in members.iter().enumerate() {
            if member.producer_route().is_none() {
                return false;
            }
            let member_key = WorthQueryApplicationAttemptLookupKey::from_identity(
                member.terminal.affinity_identity(),
            );
            if members[..ordinal]
                .iter()
                .any(|prior| prior.terminal.same_session(&member.terminal))
            {
                return false;
            }
            let Some(WorthQueryApplicationAttemptEntry::Registered { state, .. }) =
                self.attempts.get(&member_key)
            else {
                return false;
            };
            if !state.is_coupled_ready()
                || !state.attempt().affinity().same_session(&member.terminal)
            {
                return false;
            }
        }
        for member in members {
            let member_key = WorthQueryApplicationAttemptLookupKey::from_identity(
                member.terminal.affinity_identity(),
            );
            let (identity, state) = self.take_registered(member_key);
            let (attempt, work) = state.take_coupled_parts();
            member.owned = Some(OwnedCoupledContribution {
                attempt,
                work,
                commit: None,
                _completion: WorthQueryApplicationAttemptCompletion::new(
                    attempts.clone(),
                    member_key,
                    identity,
                ),
            });
        }
        true
    }

    fn take_registered(
        &mut self,
        key: WorthQueryApplicationAttemptLookupKey,
    ) -> (u64, WorthQueryApplicationAttemptState) {
        // Keep the reserved index slot and completion key while checking out the
        // phase; do not move the large Native candidate through B-tree edits.
        let slot = self
            .attempts
            .get_mut(&key)
            .expect("prechecked registered attempt");
        let WorthQueryApplicationAttemptEntry::Registered { identity, .. } = slot else {
            unreachable!("prechecked registration")
        };
        let identity = *identity;
        let WorthQueryApplicationAttemptEntry::Registered { state, .. } = std::mem::replace(
            slot,
            WorthQueryApplicationAttemptEntry::Committing { identity },
        ) else {
            unreachable!()
        };
        (identity, state)
    }
}

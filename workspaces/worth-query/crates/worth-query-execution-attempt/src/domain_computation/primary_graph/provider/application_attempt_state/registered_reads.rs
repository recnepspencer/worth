//! Exact transient registration associated with a captured primary read set.
use super::*;
use worth_foundational_identities::facade::CanonicalDigestId;

#[derive(Clone)]
pub struct RegisteredPrimaryRead {
    identity: u64,
    installation_contract_digest: CanonicalDigestId,
    facts: Arc<crate::domain_computation::primary_graph::ApplicationFactTable>,
}
impl RegisteredPrimaryRead {
    pub fn facts(&self) -> &Arc<crate::domain_computation::primary_graph::ApplicationFactTable> {
        &self.facts
    }
}
impl WorthQueryPrimaryGraphApplicationAttemptStore {
    pub fn registered_read(
        &self,
        session: WorthQueryProviderSessionView<'_>,
        installation_contract_digest: CanonicalDigestId,
    ) -> Option<RegisteredPrimaryRead> {
        let key = WorthQueryApplicationAttemptLookupKey::from_identity(session.affinity_identity());
        let WorthQueryApplicationAttemptEntry::Registered { identity, state } =
            self.attempts.get(&key)?
        else {
            return None;
        };
        let attempt = state.attempt();
        attempt
            .affinity()
            .admits_session(session)
            .then(|| RegisteredPrimaryRead {
                identity: *identity,
                installation_contract_digest,
                facts: attempt.shared_facts(),
            })
    }
    pub fn retains_registered_read(
        &self,
        session: WorthQueryProviderSessionView<'_>,
        captured: &RegisteredPrimaryRead,
        installation_contract_digest: CanonicalDigestId,
    ) -> bool {
        self.registered_read(session, installation_contract_digest)
            .is_some_and(|current| {
                current.identity == captured.identity
                    && current.installation_contract_digest == captured.installation_contract_digest
                    && Arc::ptr_eq(&current.facts, &captured.facts)
            })
    }
}

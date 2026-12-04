//! Positive principal mapping facts for an exact, freshly selected World head.
use super::ResolvedPrincipalMapping;
use crate::basis::WorthQueryProductBranchReadIdentity;
use std::sync::Mutex;
use worth_query_declaration::facade::authentication::WorthQueryExternalPrincipalIdentity;
use worth_query_installation::facade::WorthQueryInstalledApplicationQueryIdentity;
use worth_runtime_world::facade::ProductBranchObservation;

/// One entry per installed runtime. Retains no World, Native, or authorization lease.
#[derive(Default)]
pub(crate) struct PrincipalReadReuse {
    entry: Mutex<Option<PrincipalReadEntry>>,
}

struct PrincipalReadEntry {
    runtime: u64,
    head: WorthQueryProductBranchReadIdentity,
    query: WorthQueryInstalledApplicationQueryIdentity,
    binding: String,
    subject: WorthQueryExternalPrincipalIdentity,
    mapping: ResolvedPrincipalMapping,
}

pub(super) struct PrincipalReadKey<'a> {
    pub head: &'a ProductBranchObservation,
    pub query: &'a WorthQueryInstalledApplicationQueryIdentity,
    pub binding: &'a str,
    pub subject: &'a WorthQueryExternalPrincipalIdentity,
}

impl PrincipalReadKey<'_> {
    fn runtime(&self) -> u64 {
        self.head
            .basis()
            .relational_basis()
            .identity()
            .runtime_instance_id()
    }

    fn matches(&self, entry: &PrincipalReadEntry) -> bool {
        let Self {
            head,
            query,
            binding,
            subject,
        } = self;
        let PrincipalReadEntry {
            runtime,
            head: selected,
            query: installed,
            binding: installed_binding,
            subject: external,
            mapping: _,
        } = entry;
        *runtime == self.runtime()
            && selected.matches_observation(head)
            && selected.output_history_cutoff() == head.output_history_cutoff()
            && installed == *query
            && installed_binding == *binding
            && external == *subject
    }
}

impl PrincipalReadReuse {
    pub(super) fn get(&self, key: &PrincipalReadKey<'_>) -> Option<ResolvedPrincipalMapping> {
        let entry = self.entry.lock().ok()?;
        let entry = entry.as_ref().filter(|entry| key.matches(entry))?;
        Some(entry.mapping.clone())
    }

    pub(super) fn remember(&self, key: PrincipalReadKey<'_>, mapping: ResolvedPrincipalMapping) {
        let runtime = key.runtime();
        let PrincipalReadKey {
            head,
            query,
            binding,
            subject,
        } = key;
        let entry = PrincipalReadEntry {
            runtime,
            head: WorthQueryProductBranchReadIdentity::from_observation(head),
            query: query.clone(),
            binding: binding.to_owned(),
            subject: subject.clone(),
            mapping,
        };
        let previous = self
            .entry
            .lock()
            .ok()
            .and_then(|mut stored| stored.replace(entry));
        drop(previous);
    }
}

//! A navigated head selects an already-retained commit occurrence.
use super::*;

impl CompositeRuntimeWorldCommit {
    /// The same commit occurrence bound to the component heads a navigation
    /// installed. Its identity, lineage and recorded component evidence are
    /// the commit's own and unchanged; only the binding to the owners' current
    /// heads is new, because each component head advanced its generation to
    /// select this commit again.
    pub(crate) fn navigated(
        target: &CompositeRuntimeWorldCommit,
        basis: AdmittedCompositeRuntimeWorldBasis,
    ) -> Result<Self, CompositeCommitConstructionDenial> {
        require_owner(target.identity().owner_identity(), basis.owner_identity())?;
        Ok(Self {
            identity: target.identity().clone(),
            basis: Some(basis),
            lineage: target.lineage.clone(),
            component_evidence: target.component_evidence.clone(),
            caller_correlation: target.caller_correlation,
            navigated: true,
            _memory: None,
        })
    }

    pub(crate) const fn is_navigated(&self) -> bool {
        self.navigated
    }

    pub(crate) fn matches_navigated_entry(&self, entry: &Self) -> bool {
        self.navigated
            && self.identity == entry.identity
            && self.lineage.provenance == entry.lineage.provenance
            && self.lineage.ancestry.generation() == entry.lineage.ancestry.generation()
            && self.lineage.ancestry.parent() == entry.lineage.ancestry.parent()
            && self.component_evidence == entry.component_evidence
            && self.caller_correlation == entry.caller_correlation
            && self
                .basis()
                .relational_basis()
                .descriptor()
                .reference()
                .target()
                == entry
                    .basis()
                    .relational_basis()
                    .descriptor()
                    .reference()
                    .target()
    }
}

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
            _memory: None,
        })
    }
}

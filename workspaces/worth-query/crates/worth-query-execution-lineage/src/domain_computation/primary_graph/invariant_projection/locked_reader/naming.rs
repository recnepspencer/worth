//! Persistent-name resolution beside this reader's identity and fragment reads.
//!
//! It reads through the inspection envelope, so it is the same resolution an
//! operation's decision reader runs: the committed name index at this reader's
//! snapshot, kind verification, live records admitted into the realized scope,
//! and the same work allowance. No operation is being decided, so there are no
//! contracts to read under and no decision to record facts for.

use super::super::operation_reader::naming::{
    WorthQueryDecisionNameDenial, WorthQueryDecisionNameResolution,
};
use super::WorthQueryApplicationInvariantProjectionReader as Reader;
use worth_query_declaration::facade::application_naming::{
    NameSelection, WorthQueryName, WorthQueryNamedKind,
};
use worth_query_declaration::facade::application_schema::ApplicationEntityMarkerIdentity;
use worth_query_installation::facade::ApplicationSchema;

impl<Schema: ApplicationSchema> Reader<'_, Schema> {
    /// Resolves a held entity name at this reader's snapshot under
    /// `selection`. Resolved records come back as identities this reader can
    /// read further. The outer result is the read's admission; the inner one
    /// is resolution's own typed outcome.
    ///
    /// Several live candidates under a selection that names one refuse
    /// `Ambiguous`, each with the owners its kind's declared owner chain
    /// reaches; resolution never picks one.
    ///
    /// Complexity: O(lineage path from `held` to its frontier) plus the owner
    /// chain of each matched record, all charged to this projection's work
    /// budget; never O(names) or O(commits).
    pub fn resolve<Entity>(
        &mut self,
        held: &WorthQueryName<Entity>,
        selection: &NameSelection,
    ) -> Result<WorthQueryDecisionNameResolution<Schema, Entity>, WorthQueryDecisionNameDenial>
    where
        Entity: ApplicationEntityMarkerIdentity<Schema> + WorthQueryNamedKind,
    {
        let (resolved, _) = self.inspect::<(), _>(None, None, |reader| {
            reader.resolve_scoped(None, held, selection)
        });
        resolved
    }
}

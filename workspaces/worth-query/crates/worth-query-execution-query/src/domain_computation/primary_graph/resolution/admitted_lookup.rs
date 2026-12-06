//! One exact-root principal identity lookup under the carried request meter.

use worth_query_execution_contracts::facade::WorthQueryPrincipalResolutionRefusalKind as PrincipalRefusal;
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::indexes::{
    BoundedEntityFieldLookupDenial, BoundedEntityFieldLookupDenialKind,
    BoundedEntityFieldLookupOutcome, BoundedEntityFieldSelectedLookup, BoundedIndexParityMode,
};
use worth_relational::facade::runtime::VisibilityProjectionView;

use super::WorthQueryPrimaryPrincipalBindingLayout;
use super::WorthQueryPrincipalResolutionMode;
use worth_foundational::facade::AspectValue;
use worth_query_execution_contracts::facade::WorthQueryPrincipalResolutionDenialKind;

#[derive(Debug)]
pub enum AdmittedPrincipalLookupStop {
    Index(BoundedEntityFieldLookupDenialKind),
    Semantic(WorthQueryPrincipalResolutionDenialKind),
}

/// The sole indexed candidate is already compared to this expected identity
/// on this issued view. Its private fields keep that association together for
/// the immediately following mapping observation.
pub struct CheckedMappingCandidate<'view, 'resolution, 'identity> {
    view: &'view VisibilityProjectionView,
    resolution: &'resolution PrincipalLookup<'identity>,
    mapping: EntityId,
    examined_count: usize,
}

pub(super) struct PrincipalLookup<'a> {
    pub layout: &'a WorthQueryPrimaryPrincipalBindingLayout,
    pub expected_identity: &'a AspectValue,
    pub mode: WorthQueryPrincipalResolutionMode,
}

impl<'view, 'resolution, 'identity> CheckedMappingCandidate<'view, 'resolution, 'identity> {
    pub fn view(&self) -> &'view VisibilityProjectionView {
        self.view
    }

    pub(super) fn resolution(&self) -> &'resolution PrincipalLookup<'identity> {
        self.resolution
    }

    pub fn mapping(&self) -> EntityId {
        self.mapping
    }

    pub fn examined_count(&self) -> usize {
        self.examined_count
    }
}

/// Native selection, candidate verification and Certification parity share
/// this same admission. The issued selected view avoids copying a snapshot or
/// rebuilding a second principal/index authority.
pub fn resolve_unique_mapping_candidate<'view, 'resolution, 'identity>(
    view: &'view VisibilityProjectionView,
    resolution: &'resolution PrincipalLookup<'identity>,
    find: impl FnOnce(
        BoundedEntityFieldSelectedLookup<'_>,
        BoundedIndexParityMode,
    ) -> Result<BoundedEntityFieldLookupOutcome, BoundedEntityFieldLookupDenial>,
) -> Result<CheckedMappingCandidate<'view, 'resolution, 'identity>, AdmittedPrincipalLookupStop> {
    use AdmittedPrincipalLookupStop as Stop;
    let parity = match resolution.mode {
        WorthQueryPrincipalResolutionMode::Ordinary => BoundedIndexParityMode::Production,
        WorthQueryPrincipalResolutionMode::Certification => BoundedIndexParityMode::Certification,
    };
    let lookup = find(
        BoundedEntityFieldSelectedLookup::new(
            view,
            resolution.layout.index_id,
            resolution.layout.mapping_kind,
            resolution.layout.identity_locator(),
            resolution.expected_identity,
            2,
        ),
        parity,
    )
    .map_err(|denial| Stop::Index(denial.kind()))?;
    if lookup.overflowed() || lookup.candidate_entity_ids().len() > 1 {
        return Err(Stop::Semantic(
            WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::AmbiguousPrincipal),
        ));
    }
    let mapping = lookup
        .candidate_entity_ids()
        .first()
        .copied()
        .ok_or(Stop::Semantic(
            WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::UnknownPrincipal),
        ))?;

    Ok(CheckedMappingCandidate {
        view,
        resolution,
        mapping,
        examined_count: lookup.examined_entry_count(),
    })
}

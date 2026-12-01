//! The recorded minting inputs for continuity-preserving replacements.

use super::contracts::lineage::data::name_resolution::PersistentNameKey;
use super::{
    CanonicalCommitEnvelope, DurabilityError, LineageEventKind, LineageId, LineageSubject,
    LineageSubsystem, PersistentNameBirthParts, PersistentNameIdentity, RecoveryFailureClass,
};

pub(super) type Regenerated = (
    LineageSubject,
    LineageId,
    LineageId,
    PersistentNameIdentity,
    PersistentNameBirthParts,
);

/// Each regeneration (a `Replace` keeping its name) with the birth parts the
/// branch's index ingested from persisted events, read before the basis guard.
pub(super) fn regenerated_births(
    lineage: &LineageSubsystem,
    envelope: &CanonicalCommitEnvelope,
) -> Result<Vec<Regenerated>, DurabilityError> {
    let mut births = Vec::new();
    for event in envelope.lineage_events() {
        let (LineageEventKind::Replace, Some(name), [source], [created]) = (
            event.kind(),
            event.kept_name(),
            event.sources(),
            event.targets(),
        ) else {
            continue;
        };
        let key = match event.subject() {
            LineageSubject::Entity => PersistentNameKey::Entity(name),
            LineageSubject::Relation => PersistentNameKey::Relation(name),
        };
        let parts = lineage.read_name_index(&envelope.branch_context, |index, scope| {
            index.and_then(|index| index.recorded_birth(key, scope).cloned())
        });
        let Ok(Some(parts)) = parts else {
            let detail = format!(
                "regenerated name {} has no recorded birth",
                name.render_hex()
            );
            return Err(DurabilityError::new(
                RecoveryFailureClass::ReplayFailure,
                detail,
            ));
        };
        births.push((event.subject(), *source, *created, name, parts));
    }
    Ok(births)
}

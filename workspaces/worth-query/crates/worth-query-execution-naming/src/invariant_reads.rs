//! Name and birth reads an installed invariant makes over the commit under
//! evaluation, through the same kind and birth admission tracked readers use.
//!
//! The invariant's posture decides what is recorded: the committed posture
//! reads the branch's names at the proposal's basis; the proposed posture
//! also reads the names the commit itself mints, keeps and ends. Every answer
//! is verified against the installed scheme that governs it, so a name of
//! another kind refuses typed and never decodes.

use worth_query_declaration::facade::application_naming::{RecordedNameBirth, WorthQueryName};
use worth_query_declaration::facade::application_schema::{
    fragment, ApplicationEntityMarkerIdentity,
};
use worth_relational::facade::identity::{EntityId, RelationId};
use worth_relational::facade::lineage::{LineageRecordTarget, PersistentNameSubjectKind};
use worth_relational::facade::runtime::{
    CustomInvariantNameReadDenial, CustomInvariantNameReads, CustomInvariantRecordName,
};

use crate::admission::{
    admit_birth_of, kind_verified_resolved_name, InInvariant, RecordedNames, RequestedSubject,
};
use crate::tracked_resolution::ExecutionNameReadDenial;
pub mod resolution;

/// The outer refusal is the invariant's name source; the inner one the read.
pub type InvariantNameRead<T> =
    Result<Result<T, ExecutionNameReadDenial>, CustomInvariantNameReadDenial>;

/// The admitted `WorthQueryName<Entity>` `entity` carries in `names`'
/// posture. Refuses typed when it carries none, when its name ended in that
/// posture, or when its name's scheme governs another kind.
///
/// Complexity: O(1) expected index probes, or O(log r) in the commit's r
/// named records.
pub fn invariant_entity_name_of<Schema, Entity>(
    names: &CustomInvariantNameReads<'_>,
    entity_id: EntityId,
) -> InvariantNameRead<WorthQueryName<Entity>>
where
    Entity: ApplicationEntityMarkerIdentity<Schema>,
{
    let record = LineageRecordTarget::Entity(entity_id);
    names.read(|view| {
        let carried = view.record_name(record);
        name_in(
            &InInvariant { names, view },
            carried,
            record,
            entity::<Schema, Entity>(),
        )
    })
}

/// The admitted name `record` carries in `names`, given what it carries.
pub(crate) fn name_in<K>(
    names: &impl RecordedNames,
    carried: CustomInvariantRecordName,
    record: LineageRecordTarget,
    requested: RequestedSubject<'_>,
) -> Result<WorthQueryName<K>, ExecutionNameReadDenial> {
    match carried {
        CustomInvariantRecordName::Named(key) => kind_verified_resolved_name(names, key, requested),
        CustomInvariantRecordName::Ended => {
            Err(ExecutionNameReadDenial::RecordNoLongerNamed { record })
        }
        CustomInvariantRecordName::Unnamed => {
            Err(ExecutionNameReadDenial::RecordNotNamed { record })
        }
    }
}

/// The recorded birth of a held entity name in `names`' posture, decoded
/// with [`RecordedNameBirth::decode`]. A name the commit mints answers with
/// the exact parts finalization records. Refuses `UnknownName` for a name
/// not recorded in that posture.
///
/// Complexity: O(1) expected probes per parent and per referenced name, plus
/// O(B) for the B discriminator bytes.
pub fn invariant_entity_birth_of<Schema, Entity>(
    names: &CustomInvariantNameReads<'_>,
    held: &WorthQueryName<Entity>,
) -> InvariantNameRead<RecordedNameBirth<Entity>>
where
    Entity: ApplicationEntityMarkerIdentity<Schema>,
{
    birth_of(names, held, entity::<Schema, Entity>())
}

pub fn invariant_relation_name_of<Relation: fragment::Relation>(
    names: &CustomInvariantNameReads<'_>,
    relation_id: RelationId,
) -> InvariantNameRead<WorthQueryName<Relation>> {
    let record = LineageRecordTarget::Relation(relation_id);
    names.read(|view| {
        name_in(
            &InInvariant { names, view },
            view.record_name(record),
            record,
            relation::<Relation>(),
        )
    })
}

pub fn invariant_relation_birth_of<Relation: fragment::Relation>(
    names: &CustomInvariantNameReads<'_>,
    held: &WorthQueryName<Relation>,
) -> InvariantNameRead<RecordedNameBirth<Relation>> {
    birth_of(names, held, relation::<Relation>())
}

fn birth_of<K>(
    names: &CustomInvariantNameReads<'_>,
    held: &WorthQueryName<K>,
    requested: RequestedSubject<'_>,
) -> InvariantNameRead<RecordedNameBirth<K>> {
    names.read(|view| {
        let key = view
            .recorded_name(requested.kind, held.as_bytes())
            .ok_or(ExecutionNameReadDenial::UnknownName)?;
        admit_birth_of(&InInvariant { names, view }, key, requested)
    })
}

pub(crate) const fn relation<Relation: fragment::Relation>() -> RequestedSubject<'static> {
    RequestedSubject {
        kind: PersistentNameSubjectKind::Relation,
        name: Relation::NAME,
    }
}

pub(crate) const fn entity<Schema, Entity: ApplicationEntityMarkerIdentity<Schema>>(
) -> RequestedSubject<'static> {
    RequestedSubject {
        kind: PersistentNameSubjectKind::Entity,
        name: Entity::IDENTIFIER,
    }
}

//! What producers derived since the merge bases. A merge decides what authors
//! wrote and sets derived output aside: the target keeps its own, and derives
//! again what the merged records change.
use std::collections::{BTreeMap, BTreeSet};

use worth_foundational::facade::AspectValue;
use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::identity::{EntityId, RelationId};
use worth_relational::facade::mvcc::RequiredOutputPublicationMeaning as Produced;

use super::draft::Fate;
use super::opened_sides::OpenedSides;
use super::policies::FieldRef;
use super::regions::{TouchedRecord, TouchedRecords};
use super::WorthQueryBranchMergeDenial as Denial;
use crate::domain_computation::primary_graph::schema_layout::{
    PrimaryGraphKindOwner as Owner, WorthQueryPrimaryGraphLayout,
};
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;

/// One output a producer family derived from one authored record.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct WorthQueryDerivedOutput {
    pub(super) family: String,
    pub(super) source: EntityId,
    /// The source record's value of its family's scope column, as the merged
    /// records hold it. A merge may give the record another identity.
    pub(super) key: Option<AspectValue>,
}

/// Outputs are of one route each: a family and a source record.
impl Ord for WorthQueryDerivedOutput {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (&self.family, self.source).cmp(&(&other.family, other.source))
    }
}

impl PartialOrd for WorthQueryDerivedOutput {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl WorthQueryDerivedOutput {
    /// The family's declared identity.
    pub fn family(&self) -> &str {
        &self.family
    }

    /// The scope key the output's source record is found by on the target.
    pub const fn key(&self) -> Option<&AspectValue> {
        self.key.as_ref()
    }

    /// The source record's identity on the target.
    pub const fn source(&self) -> EntityId {
        self.source
    }
}

/// The installed families whose output depends on its inputs alone, so deriving
/// it again gives what a first derivation would, by the column each source
/// query is scoped by.
#[derive(Debug, Default)]
pub(super) struct FreshFamilies(BTreeMap<String, (String, String, String)>);

impl FreshFamilies {
    pub(super) fn installed<Schema: ApplicationSchema>(
        application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    ) -> Self {
        let installed = &application.inner.installed_producers;
        Self(installed.fresh_output_families())
    }

    /// The field a family's source record is scoped by.
    pub(super) fn scope(
        &self,
        layout: &WorthQueryPrimaryGraphLayout,
        family: &str,
    ) -> Option<FieldRef> {
        let (entity, aspect, field) = self.0.get(family)?;
        FieldRef::of(&layout.field(entity, aspect, field)?.locator)
    }
}

impl FreshFamilies {
    /// The outputs whose source record the merged records hold, each with the
    /// key it is found by there. A record restored under a new identity keeps
    /// its key; one the merge removes derives nothing.
    pub(super) fn keyed(
        &self,
        layout: &WorthQueryPrimaryGraphLayout,
        (sides, fates): (&OpenedSides<'_, '_>, &BTreeMap<EntityId, Fate>),
        outputs: impl Iterator<Item = WorthQueryDerivedOutput>,
    ) -> Result<BTreeSet<WorthQueryDerivedOutput>, Denial> {
        let mut keyed = BTreeSet::new();
        for mut output in outputs {
            // Every touched record is named as the target names it.
            output.source = sides.correspondence.in_target(output.source);
            let restored = fates.get(&output.source) == Some(&Fate::Restored);
            if !restored && !sides.named_by_value(fates, output.source)? {
                continue;
            }
            let held = sides.any_entity(output.source)?;
            let field = self.scope(layout, &output.family);
            output.key = held
                .zip(field)
                .and_then(|(held, field)| held.fields.get(&field).cloned());
            keyed.insert(output);
        }
        Ok(keyed)
    }
}

/// What reading a commit's touches does with derived output.
#[derive(Clone, Copy)]
pub(super) enum DerivedTouches<'a> {
    Refused,
    /// Set aside where its family is freshly evaluated.
    SetAside(&'a FreshFamilies),
}

impl DerivedTouches<'_> {
    pub(super) fn sets_aside(self, produced: Option<&Produced>) -> bool {
        match (self, produced) {
            (Self::SetAside(fresh), Some(produced)) => fresh.0.contains_key(&produced.family),
            _ => false,
        }
    }

    /// Whether every output member is set aside, whatever wrote it.
    pub(super) const fn sets_aside_members(self) -> bool {
        matches!(self, Self::SetAside(_))
    }

    /// Why a producer commit's output is not set aside.
    pub(super) fn refusal(self, family: Option<&String>) -> Denial {
        match (self, family) {
            (Self::SetAside(_), Some(family)) => Denial::DerivedOutputDependsOnHistory {
                family: family.clone(),
            },
            _ => Denial::DerivedOutputMergeNotYetAdmitted,
        }
    }
}

/// The records some commits derived, and the outputs they are of.
#[derive(Clone, Debug, Default)]
pub(super) struct DerivedRecords {
    entities: BTreeSet<EntityId>,
    relations: BTreeSet<RelationId>,
    outputs: BTreeSet<WorthQueryDerivedOutput>,
}

impl DerivedRecords {
    pub(super) fn extend(&mut self, other: &Self) {
        self.entities.extend(&other.entities);
        self.relations.extend(&other.relations);
        self.outputs.extend(other.outputs.iter().cloned());
    }

    pub(super) fn outputs(&self) -> impl Iterator<Item = &WorthQueryDerivedOutput> {
        self.outputs.iter()
    }

    /// Whether an author also wrote a record a producer derived. Deriving it
    /// again would lose what the author wrote.
    ///
    /// Complexity: O(derived records * log(authored records)).
    pub(super) fn were_authored(&self, authored: &TouchedRecords) -> bool {
        let entities = self.entities.iter();
        let relations = self.relations.iter();
        entities
            .into_iter()
            .any(|id| authored.entities.contains(id))
            || relations
                .into_iter()
                .any(|id| authored.relations.contains(id))
    }
}

impl TouchedRecords {
    /// Note a record `produced` derived. Only an application's own records are
    /// derived: a producer's receipts are the branch's, as any operation's are.
    pub(super) fn set_aside(
        &mut self,
        layout: &WorthQueryPrimaryGraphLayout,
        record: TouchedRecord,
        produced: &Produced,
    ) -> Result<(), Denial> {
        match (record.owner(layout)?, record) {
            (Owner::Application | Owner::Naming, TouchedRecord::Entity(id, _)) => {
                self.derived.entities.insert(id);
            }
            (Owner::Application | Owner::Naming, TouchedRecord::Relation(id, _)) => {
                self.derived.relations.insert(id);
            }
            _ => return self.note(layout, record, true, false),
        }
        self.derived.outputs.insert(WorthQueryDerivedOutput {
            family: produced.family.clone(),
            source: produced.source_scope,
            key: None,
        });
        Ok(())
    }

    /// Classify one touch of a settlement-coupled commit: set aside fresh
    /// derived records, mark history-dependent ones, and note authored ones.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn note_settlement_coupled(
        &mut self,
        layout: &WorthQueryPrimaryGraphLayout,
        derived: DerivedTouches<'_>,
        origins: &[(worth_relational::facade::transactions::RecordRef, &Produced)],
        record: TouchedRecord,
        visible: bool,
        dependent: &mut Self,
        families: &mut BTreeSet<String>,
    ) -> Result<(), Denial> {
        let origin = origins
            .iter()
            .find(|(id, _)| *id == record.record_ref())
            .map(|(_, meaning)| *meaning);
        match origin {
            Some(meaning) if derived.sets_aside(Some(meaning)) => {
                self.set_aside(layout, record, meaning)
            }
            Some(meaning) => {
                families.insert(meaning.family.clone());
                dependent.note(layout, record, visible, false)
            }
            None => self.note(layout, record, visible, false),
        }
    }
}

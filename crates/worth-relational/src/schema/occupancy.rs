//! Each occupied address is one internal co-disclosed child. Its ordinary
//! derived aspects, ownership entries and name pools use its fresh row id.
use super::{
    AspectDecl, DerivedDecl, DerivedOutput, Observed, Reach, RelationDecl, Schema, SchemaBuilder,
};
use crate::rows::{class_child_id, RowKey, StoredCell, SystemCluster};
use crate::Error;
use std::collections::{BTreeMap, BTreeSet};
use worth_authz::{FieldPolicy, RelationKind};
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_value::{DeleteRule, GraphLaw, InlineBytes, Value};

/// The relation kinds and two-ended row layouts in a component declaration.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
// v2-guard: plain-data
pub struct ComponentInputs {
    pub prescribed: Option<SchemaAspectId>,
    pub relations: BTreeSet<u32>,
    pub links: BTreeMap<TableId, LinkInputs>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
// v2-guard: plain-data
pub struct LinkInputs {
    pub via: SchemaAspectId,
    pub from: SchemaAspectId,
    pub to: SchemaAspectId,
    pub participates: Option<SchemaAspectId>,
}

impl LinkInputs {
    fn fields(&self) -> impl Iterator<Item = SchemaAspectId> {
        [self.via, self.from, self.to]
            .into_iter()
            .chain(self.participates)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
// v2-guard: plain-data
pub struct GroupInputs {
    pub name: &'static str,
    pub row: TableId,
    pub owner: TableId,
    pub via: SchemaAspectId,
    pub fields: Vec<SchemaAspectId>,
    pub components: Option<ComponentInputs>,
    pub output: SchemaAspectId,
    pub reference: SchemaAspectId,
    pub key: SchemaAspectId,
}

impl GroupInputs {
    pub(crate) fn table(&self) -> TableId {
        TableId::derive(self.name)
    }

    pub(crate) fn prior(
        &self,
        row: Option<&StoredCell>,
        key: &InlineBytes,
    ) -> Result<(Option<EntityId>, u64), Error> {
        let Some(row) = row else {
            return Ok((None, 0));
        };
        match row.fields()? {
            [Value::Entity(id), Value::UInt(count), Value::Bytes(held)]
                if key == held && id.table() == self.table() && *count > 0 =>
            {
                Ok((Some(*id), *count))
            }
            _ => Err(Error::Corrupt("occupied group address")),
        }
    }

    pub(crate) fn address(&self, owner: EntityId, key: &InlineBytes) -> RowKey {
        RowKey::system(SystemCluster::Groups, owner, self.output).with_item(class_child_id(
            self.table(),
            owner,
            key.as_bytes(),
        ))
    }

    pub(crate) fn reverse(&self, member: EntityId) -> RowKey {
        RowKey::system(SystemCluster::Groups, member, self.output)
    }

    pub(crate) fn members(&self, group: EntityId) -> RowKey {
        RowKey::system(SystemCluster::Groups, group, self.output)
    }

    pub(crate) fn encode(values: &Vec<Value>) -> Result<InlineBytes, Error> {
        let bytes =
            worth_value::encode_column(values).map_err(|_| Error::Schema("group key encoding"))?;
        // Both directory and reverse postings store the entire encoded tuple.
        if bytes.as_bytes().len() >= crate::rows::SPILL_THRESHOLD_BYTES {
            return Err(crate::rows::key_over_budget());
        }
        InlineBytes::try_new(bytes.into_vec()).map_err(|_| crate::rows::key_over_budget())
    }
}

impl SchemaBuilder {
    /// Installs the one managed writer shared by all consumers of this group.
    pub fn managed_group(mut self, inputs: GroupInputs) -> Result<Self, Error> {
        let table = inputs.table();
        let owner = inputs.owner;
        let reference = inputs.reference;
        let width = if let Some(c) = &inputs.components {
            if !inputs.fields.is_empty() || (c.links.is_empty() && c.relations.is_empty()) {
                return Err(Error::Schema("invalid component inputs"));
            }
            1
        } else {
            inputs.fields.len()
        };
        if self.0.tables.contains(&table) || !(1..=4).contains(&width) {
            return Err(Error::Schema("invalid managed group declaration"));
        }
        let kind = worth_id::name_id("disclosed", inputs.name);
        if self.0.relations.contains_key(&kind)
            || [inputs.output, inputs.reference, inputs.key]
                .iter()
                .any(|a| self.0.aspects.contains_key(a))
            || std::sync::Arc::make_mut(&mut self.0.classes)
                .bind_reference(inputs.row, inputs.via)?
                != owner
        {
            return Err(Error::Schema(
                "conflicting group identity or disclosure owner",
            ));
        }
        let relation = RelationDecl::new(kind, table, owner).laws(&[
            GraphLaw::Cardinality {
                max_out: Some(1),
                max_in: None,
            },
            GraphLaw::SamePartition,
            GraphLaw::OnDelete(DeleteRule::Cascade),
        ]);
        self.0.policy = self.0.policy.inherit_through(RelationKind::new(kind));
        let mut writer = DerivedDecl::tracked(inputs.output, |_, _| Ok(DerivedOutput::Absent))
            .emits(table)
            .disclosed_emission(table, reference)
            .observes(Observed::Names(inputs.row), Reach::Settled);
        let mut fields = inputs
            .fields
            .iter()
            .copied()
            .chain([inputs.via])
            .map(|f| (inputs.row, f))
            .collect::<Vec<_>>();
        if let Some(components) = &inputs.components {
            fields.extend(components.prescribed.map(|f| (inputs.row, f)));
            for &relation in &components.relations {
                let edge = self
                    .0
                    .relations
                    .get(&relation)
                    .ok_or(Error::UnknownRelation(relation))?;
                if edge.from() != inputs.row
                    || edge.to() != inputs.row
                    || !edge.same_partition()
                    || edge.identified().is_some()
                {
                    return Err(Error::Schema(
                        "components require owner-local plain relations",
                    ));
                }
                writer = writer.observes(
                    Observed::Edges {
                        relation,
                        direction: super::EdgeDirection::Both,
                    },
                    Reach::Settled,
                );
            }
            for (&row, link) in &components.links {
                if row == inputs.row
                    || link.from == link.to
                    || std::sync::Arc::make_mut(&mut self.0.classes)
                        .bind_reference(row, link.via)?
                        != owner
                {
                    return Err(Error::Schema("invalid component link owner or endpoints"));
                }
                writer = writer.observes(Observed::Names(row), Reach::Settled);
                fields.extend(link.fields().map(|f| (row, f)));
            }
        }
        for (row, field) in fields {
            let aspect = self
                .0
                .aspects
                .get(&field)
                .ok_or(Error::UnknownAspect(field))?;
            if aspect.table() != row || aspect.policies() != [FieldPolicy::Open] {
                return Err(Error::Schema(
                    "group membership must be open on the grouped row",
                ));
            }
            writer = writer.observes(Observed::Aspect(field), Reach::Settled);
        }
        let builder = self
            .table(table)
            .relation(relation)
            .disclosed_with(table, owner, kind)
            .aspect(AspectDecl::fields(
                inputs.output,
                owner,
                &[FieldPolicy::Open],
            ))
            .aspect(AspectDecl::fields(reference, table, &[FieldPolicy::Open]))
            .aspect(AspectDecl::fields(
                inputs.key,
                table,
                &vec![FieldPolicy::Open; width],
            ));
        writer.occupancy = Some(std::sync::Arc::new(inputs));
        Ok(builder.derived(writer))
    }
}

impl Schema {
    pub(crate) fn groups(&self) -> impl Iterator<Item = (&DerivedDecl, &GroupInputs)> {
        self.0.group_writers.iter().filter_map(|&number| {
            let d = self.derived().get(worth_id::u32_to_usize(number))?;
            Some((d, d.occupancy.as_deref()?))
        })
    }
    pub(crate) fn affects_groups(&self, key: RowKey) -> bool {
        self.groups().any(|(_, g)| g.relevant(key))
    }
}

impl GroupInputs {
    pub(crate) fn relevant(&self, key: RowKey) -> bool {
        let entity = key.entity();
        let presence = key == crate::rows::directory_key(entity);
        if let Some(c) = &self.components {
            if let Some(edge) = crate::rows::Edge::from_out_row(&key) {
                return c.relations.contains(&edge.kind);
            }
            if let Some(link) = c.links.get(&entity.table()) {
                return presence || key.bundled() && link.fields().any(|f| f == key.aspect());
            }
        }
        entity.table() == self.row
            && (presence
                || key.bundled()
                    && (key.aspect() == self.via
                        || self.fields.contains(&key.aspect())
                        || self.components.as_ref().and_then(|c| c.prescribed)
                            == Some(key.aspect())))
    }

    pub(crate) fn component_address(
        &self,
        cell: &StoredCell,
    ) -> Result<(EntityId, EntityId), Error> {
        match cell.fields()? {
            [Value::Entity(owner), Value::Entity(label)]
                if owner.table() == self.owner && label.table() == self.row =>
            {
                Ok((*owner, *label))
            }
            _ => Err(Error::Corrupt("component reverse posting")),
        }
    }
}

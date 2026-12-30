//! Each occupied address is one internal co-disclosed child. Its ordinary
//! derived aspects, ownership entries and name pools use its fresh row id.
use super::{
    AspectDecl, DerivedDecl, DerivedOutput, Observed, Reach, RelationDecl, Schema, SchemaBuilder,
};
use crate::rows::{class_child_id, RowKey, StoredCell, SystemCluster};
use crate::Error;
use worth_authz::{FieldPolicy, RelationKind};
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_value::{DeleteRule, GraphLaw, InlineBytes, Value};

#[derive(Clone, Debug, PartialEq, Eq)]
// v2-guard: plain-data
pub struct GroupInputs {
    pub name: &'static str,
    pub row: TableId,
    pub owner: TableId,
    pub via: SchemaAspectId,
    pub fields: Vec<SchemaAspectId>,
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
        if self.0.tables.contains(&table) || !(1..=4).contains(&inputs.fields.len()) {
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
        for &field in inputs.fields.iter().chain([&inputs.via]) {
            let aspect = self
                .0
                .aspects
                .get(&field)
                .ok_or(Error::UnknownAspect(field))?;
            if aspect.table() != inputs.row || aspect.policies() != [FieldPolicy::Open] {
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
                &vec![FieldPolicy::Open; inputs.fields.len()],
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
        key.entity().table() == self.row
            && (key == crate::rows::directory_key(key.entity())
                || key.bundled()
                    && (key.aspect() == self.via || self.fields.contains(&key.aspect())))
    }
}

//! The row set is part of the settled value and participates in equality.
//! Numeric table and aspect ids are stored in their canonical wire widths.

use super::{DerivedReads, Unproduced};
use crate::rows::{StoredCell, PRESENCE};
use std::collections::{BTreeMap, BTreeSet};
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_value::{
    ColumnReader, ColumnWriter, Error, InlineBytes, TypeFingerprint, Value, WorthBinaryValue,
};

pub(crate) type Local = (u32, InlineBytes);

/// A live id or an exact local key in the relation's endpoint table.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum EmittedEndpoint {
    Local(InlineBytes),
    Live(EntityId),
    Keyed(InlineBytes),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Occurrence {
    Authored(InlineBytes),
    Renewable(InlineBytes),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum PlannedName<B = (u32, Occurrence)> {
    Birth(B),
    Split(InlineBytes, worth_schema::SplitKey),
    Merge(BTreeSet<InlineBytes>),
    /// The key whose name stays, then the keys it absorbs.
    MergeKeeping(InlineBytes, BTreeSet<InlineBytes>),
    Retire,
}

#[derive(Default)]
pub(super) struct Building {
    pub(super) children: BTreeMap<InlineBytes, InlineBytes>,
    pub(super) rows: BTreeMap<Local, super::Fields>,
    links: BTreeSet<super::emitted::Link>,
    bound: BTreeMap<(Local, u32), EmittedEndpoint>,
    pub(super) disputes: BTreeSet<super::emitted::Alternatives>,
    pub(super) names: BTreeMap<Local, PlannedName>,
}

impl Building {
    pub(super) fn freeze(self) -> super::Emissions {
        super::Emissions {
            children: self.children.into(),
            disputes: (!self.disputes.is_empty()).then(|| std::sync::Arc::new(self.disputes)),
            rows: self.rows.into(),
            links: (!self.links.is_empty()).then(|| std::sync::Arc::new(self.links)),
            names: self.names.into(),
            bound: self.bound.into(),
        }
    }
}

impl WorthBinaryValue for EmittedEndpoint {
    const FINGERPRINT: TypeFingerprint =
        TypeFingerprint::__derived_new("worth.emitted_endpoint", 2);
    const MIN_WIRE_BYTES: usize = 5;
    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        match self {
            Self::Local(key) => {
                out.write_tag_u8(0);
                out.write(key)
            }
            Self::Keyed(key) => {
                out.write_tag_u8(2);
                out.write(key)
            }
            Self::Live(id) => {
                out.write_tag_u8(1);
                out.write(id)
            }
        }
    }
    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        match input.read_tag_u8()? {
            0 => Ok(Self::Local(input.read()?)),
            1 => Ok(Self::Live(input.read()?)),
            2 => Ok(Self::Keyed(input.read()?)),
            _ => Err(Error::NonCanonical {
                reason: "unknown emitted endpoint",
            }),
        }
    }
}

impl WorthBinaryValue for PlannedName {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.emitted_name", 2);
    const MIN_WIRE_BYTES: usize = 1;
    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        match self {
            Self::Birth((scheme, Occurrence::Authored(key))) => {
                out.write_tag_u8(0);
                out.write(scheme)?;
                out.write(key)
            }
            Self::Birth((scheme, Occurrence::Renewable(key))) => {
                out.write_tag_u8(5);
                out.write(scheme)?;
                out.write(key)
            }
            Self::Split(key, label) => {
                out.write_tag_u8(1);
                out.write(key)?;
                out.write(&label.scheme)?;
                out.write(&label.context)?;
                out.write(&label.column)
            }
            Self::Retire => {
                out.write_tag_u8(3);
                Ok(())
            }
            Self::Merge(keys) => {
                out.write_tag_u8(2);
                out.write(keys)
            }
            Self::MergeKeeping(keeper, absorbed) => {
                out.write_tag_u8(4);
                out.write(keeper)?;
                out.write(absorbed)
            }
        }
    }
    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        match input.read_tag_u8()? {
            0 => Ok(Self::Birth((
                input.read()?,
                Occurrence::Authored(input.read()?),
            ))),
            5 => Ok(Self::Birth((
                input.read()?,
                Occurrence::Renewable(input.read()?),
            ))),
            1 => Ok(Self::Split(
                input.read()?,
                worth_schema::SplitKey {
                    scheme: input.read()?,
                    context: input.read()?,
                    column: input.read()?,
                },
            )),
            2 => Ok(Self::Merge(input.read()?)),
            3 => Ok(Self::Retire),
            4 => Ok(Self::MergeKeeping(input.read()?, input.read()?)),
            _ => Err(Error::NonCanonical {
                reason: "unknown emitted name plan",
            }),
        }
    }
}

impl DerivedReads<'_, '_> {
    /// Adds a complete field image to this evaluation. Only the declared
    /// writer can address a table and a local key may appear just once.
    pub fn emit(
        &mut self,
        table: TableId,
        key: InlineBytes,
        fields: Vec<(SchemaAspectId, Vec<Value>)>,
    ) -> Result<(), Unproduced> {
        self.stage(table, key, fields, None)
    }

    /// [`emit`](Self::emit) for a row computed from `witnesses` and the
    /// subject, disclosed to whoever may read every one of them. Name each
    /// row the fields, or the row's existence, were computed from: a missing
    /// one discloses what was read there. The row leaves with any of them,
    /// and nothing here tells whether they stand.
    pub fn emit_witnessed(
        &mut self,
        table: TableId,
        key: InlineBytes,
        fields: Vec<(SchemaAspectId, Vec<Value>)>,
        mut witnesses: BTreeSet<EntityId>,
    ) -> Result<(), Unproduced> {
        witnesses.insert(self.subject);
        for witness in &witnesses {
            // Wakes this writer when a witness goes.
            self.tracked(&crate::rows::directory_key(*witness))?;
        }
        let list = crate::rows::cell(witnesses.into_iter().map(Value::Entity).collect());
        self.stage(table, key, fields, Some(list))
    }

    /// The witnesses travel as the image's presence, which no field can use,
    /// so an evaluation without them keeps its stored form.
    fn stage(
        &mut self,
        table: TableId,
        key: InlineBytes,
        fields: Vec<(SchemaAspectId, Vec<Value>)>,
        witnesses: Option<StoredCell>,
    ) -> Result<(), Unproduced> {
        if self.emission_failed {
            return Err(Unproduced::refused("a previous emission failed"));
        }
        self.emission_failed = true;
        self.owns_rows()?;
        if self.schema.emitter(table) != Some(self.output)
            || self.schema.witnessed(table) != witnesses.is_some()
            || self.emitted.rows.contains_key(&(table.get(), key.clone()))
        {
            return Err(Unproduced::refused("undeclared or duplicate emitted row"));
        }
        let mut row = BTreeMap::new();
        row.extend(witnesses.map(|list| (PRESENCE.get(), list)));
        for (aspect, values) in fields {
            // Classified as it is captured, like every field a row stores.
            let values = StoredCell::from_values(values)
                .map_err(|_| Unproduced::refused("an emitted field exceeds the stored budget"))?;
            if aspect == PRESENCE
                || self.schema.produces(aspect)
                || row.insert(aspect.get(), values).is_some()
            {
                return Err(Unproduced::refused("duplicate or derived emitted field"));
            }
        }
        self.emitted.rows.insert((table.get(), key), row.into());
        self.emission_failed = false;
        Ok(())
    }

    /// Each row of a producer with keyed children belongs to one child and
    /// leaves with it, so nothing would retire a row its root emitted.
    fn owns_rows(&self) -> Result<(), Unproduced> {
        if self.children_own_rows {
            return Err(Unproduced::refused(
                "only its keyed children emit a producer's rows",
            ));
        }
        Ok(())
    }

    pub fn shares_class(&self, table: TableId) -> bool {
        self.schema.in_disclosure_class(table)
    }

    /// The typed label of split side `side` under `role` in naming scheme
    /// `scheme`, exactly as a pinned reader selects it.
    pub fn split_label<D: WorthBinaryValue + Eq>(
        &self,
        scheme: u32,
        role: u16,
        side: &D,
    ) -> Result<crate::SplitLabel, Unproduced> {
        (self.schema.split_label(scheme, role, side))
            .map_err(|error| Unproduced::refused(error.to_string()))
    }

    pub fn emit_link(
        &mut self,
        kind: u32,
        from: EmittedEndpoint,
        to: EmittedEndpoint,
    ) -> Result<(), Unproduced> {
        if self.emission_failed {
            return Err(Unproduced::refused("invalid emission"));
        }
        self.emission_failed = true;
        self.owns_rows()?;
        let relation = self
            .schema
            .relation(kind)
            .map_err(|_| Unproduced::refused("unknown link"))?;
        let (a, b) = (relation.from(), relation.to());
        let bound = relation.linked_field();
        if self.schema.link_emitter(kind) != Some(self.output) {
            return Err(Unproduced::refused("undeclared emitted link"));
        }
        for (table, endpoint) in [(a, &from), (b, &to)] {
            let valid = match endpoint {
                EmittedEndpoint::Local(k) => {
                    self.emitted.rows.contains_key(&(table.get(), k.clone()))
                }
                EmittedEndpoint::Keyed(_) => {
                    self.schema.producer(self.output).is_some_and(|(_, d)| {
                        !matches!(d.order, crate::Order::Ranked { .. })
                            && (d.targets.contains(&table)
                                || d.keys
                                    .iter()
                                    .any(|k| k.table == table && k.digest.is_some()))
                    })
                }
                EmittedEndpoint::Live(id) => id.table() == table && self.exists(*id)?,
            };
            if !valid {
                return Err(Unproduced::refused("unavailable emitted endpoint"));
            }
        }
        if let Some((aspect, _)) = bound {
            let EmittedEndpoint::Local(key) = from else {
                return Err(Unproduced::refused("a bound field requires a local source"));
            };
            let slot = ((a.get(), key), aspect.get());
            if self.emitted.bound.insert(slot, to).is_some() {
                return Err(Unproduced::refused("duplicate bound endpoint"));
            }
        } else if !self.emitted.links.insert((kind, (from, to))) {
            return Err(Unproduced::refused("duplicate emitted link"));
        }
        self.emission_failed = false;
        Ok(())
    }

    fn plan(
        &mut self,
        table: TableId,
        key: InlineBytes,
        plan: PlannedName,
    ) -> Result<(), Unproduced> {
        let row = (table.get(), key);
        if self.emission_failed
            || self.schema.witnessed(table)
            || !self.emitted.rows.contains_key(&row)
            || self.emitted.names.insert(row, plan).is_some()
        {
            self.emission_failed = true;
            return Err(Unproduced::refused("unknown or multiply named slot"));
        }
        Ok(())
    }

    pub fn emit_birth(
        &mut self,
        table: TableId,
        key: InlineBytes,
        scheme: u32,
        occurrence: InlineBytes,
    ) -> Result<(), Unproduced> {
        self.plan(
            table,
            key,
            PlannedName::Birth((scheme, Occurrence::Authored(occurrence))),
        )
    }

    /// Resolve this occurrence after landing the disclosure pool's history.
    pub fn emit_renewable_birth(
        &mut self,
        table: TableId,
        key: InlineBytes,
        scheme: u32,
        occurrence: InlineBytes,
    ) -> Result<(), Unproduced> {
        // A renewal needs the whole pool's final lineage. Nonrecursive
        // ranked groups close together, just like unranked writers.
        let cuts = self.position.is_some()
            && self
                .schema
                .producer(self.output)
                .is_none_or(|(_, decl)| self.schema.needs_rank_cuts(decl.group));
        if cuts || !self.schema.disclosed_output(table) || occurrence.as_bytes().is_empty() {
            self.emission_failed = true;
            return Err(Unproduced::refused(
                "expected a disclosed terminal birth with an occurrence",
            ));
        }
        self.plan(
            table,
            key,
            PlannedName::Birth((scheme, Occurrence::Renewable(occurrence))),
        )
    }

    pub fn emit_split<D: WorthBinaryValue + Eq>(
        &mut self,
        table: TableId,
        key: InlineBytes,
        parent: InlineBytes,
        rule: (u32, u16),
        side: &D,
    ) -> Result<(), Unproduced> {
        let label = self.schema.split_label(rule.0, rule.1, side).map_err(|_| {
            self.emission_failed = true;
            Unproduced::refused("invalid split label")
        })?;
        self.plan(table, key, PlannedName::Split(parent, label.into_key()))
    }

    pub fn emit_retirement(&mut self, table: TableId, key: InlineBytes) -> Result<(), Unproduced> {
        self.plan(table, key, PlannedName::Retire)
    }

    pub fn emit_merge(
        &mut self,
        table: TableId,
        key: InlineBytes,
        parents: BTreeSet<InlineBytes>,
    ) -> Result<(), Unproduced> {
        self.plan(table, key, PlannedName::Merge(parents))
    }

    pub fn emit_merge_keeping(
        &mut self,
        table: TableId,
        key: InlineBytes,
        keeper: InlineBytes,
        absorbed: BTreeSet<InlineBytes>,
    ) -> Result<(), Unproduced> {
        self.plan(table, key, PlannedName::MergeKeeping(keeper, absorbed))
    }
}

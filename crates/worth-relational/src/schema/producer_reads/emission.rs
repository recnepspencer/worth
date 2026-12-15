//! The row set is part of the settled value and participates in equality.
//! Numeric table and aspect ids are stored in their canonical wire widths.

use super::{DerivedReads, Unproduced};
use std::collections::{BTreeMap, BTreeSet};
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_value::{
    BlobRef, ColumnReader, ColumnWriter, Error, InlineBytes, TypeFingerprint, Value,
    WorthBinaryValue,
};

pub(crate) type Local = (u32, InlineBytes);

/// A live id or an exact local key in the relation's endpoint table.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum EmittedEndpoint {
    Local(InlineBytes),
    Live(EntityId),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum PlannedName {
    Birth(u32, InlineBytes),
    Split(InlineBytes, worth_schema::SplitKey),
    Merge(BTreeSet<InlineBytes>),
    /// The key whose name stays, then the keys it absorbs.
    MergeKeeping(InlineBytes, BTreeSet<InlineBytes>),
    Retire,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct Emissions {
    pub(crate) rows: BTreeMap<Local, BTreeMap<u32, Vec<Value>>>,
    pub(crate) links: BTreeSet<(u32, (EmittedEndpoint, EmittedEndpoint))>,
    pub(crate) names: BTreeMap<Local, PlannedName>,
    pub(crate) blobs: EmittedBlobs,
}

/// The blobs a set attached, by the reference the store answers for each.
///
/// Only the references persist and compare: a reference names its
/// content. The content rides with the evaluation that attached it until
/// its landing stores it; a settled set read back from a page or a log
/// record holds none, its blobs having landed with the commit that
/// settled it.
#[derive(Clone, Debug, Default)]
pub(crate) struct EmittedBlobs(BTreeMap<BlobRef, Option<InlineBytes>>);

impl EmittedBlobs {
    pub(crate) fn contains(&self, blob: &BlobRef) -> bool {
        self.0.contains_key(blob)
    }

    /// The content attached under `blob`, while its evaluation holds it.
    pub(crate) fn content(&self, blob: &BlobRef) -> Option<&InlineBytes> {
        self.0.get(blob).and_then(Option::as_ref)
    }

    /// Each blob whose content its evaluation still holds.
    pub(crate) fn held(&self) -> impl Iterator<Item = (&BlobRef, &InlineBytes)> {
        (self.0.iter()).filter_map(|(blob, content)| Some((blob, content.as_ref()?)))
    }
}

impl PartialEq for EmittedBlobs {
    fn eq(&self, other: &Self) -> bool {
        self.0.keys().eq(other.0.keys())
    }
}

impl Eq for EmittedBlobs {}

impl Emissions {
    pub(crate) fn is_empty(&self) -> bool {
        self.rows.is_empty() && self.links.is_empty() && self.names.is_empty()
    }
}

impl WorthBinaryValue for Emissions {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::new("worth.emissions", 2);
    const MIN_WIRE_BYTES: usize = 16;
    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write(&self.rows)?;
        out.write(&self.links)?;
        out.write(&self.names)?;
        out.write(&self.blobs.0.keys().cloned().collect::<BTreeSet<BlobRef>>())
    }
    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        Ok(Self {
            rows: input.read()?,
            links: input.read()?,
            names: input.read()?,
            blobs: EmittedBlobs(
                input
                    .read::<BTreeSet<BlobRef>>()?
                    .into_iter()
                    .map(|blob| (blob, None))
                    .collect(),
            ),
        })
    }
}

impl WorthBinaryValue for EmittedEndpoint {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::new("worth.emitted_endpoint", 1);
    const MIN_WIRE_BYTES: usize = 5;
    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        match self {
            Self::Local(key) => {
                out.write_tag_u8(0);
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
            _ => Err(Error::NonCanonical {
                reason: "unknown emitted endpoint",
            }),
        }
    }
}

impl WorthBinaryValue for PlannedName {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::new("worth.emitted_name", 1);
    const MIN_WIRE_BYTES: usize = 1;
    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        match self {
            Self::Birth(scheme, key) => {
                out.write_tag_u8(0);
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
            0 => Ok(Self::Birth(input.read()?, input.read()?)),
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
        if self.emission_failed {
            return Err(Unproduced::refused("a previous emission failed"));
        }
        self.emission_failed = true;
        if self.schema.emitter(table) != Some(self.output)
            || self.emitted.rows.contains_key(&(table.get(), key.clone()))
        {
            return Err(Unproduced::refused("undeclared or duplicate emitted row"));
        }
        let mut row = BTreeMap::new();
        for (aspect, values) in fields {
            if self.schema.produces(aspect) || row.insert(aspect.get(), values).is_some() {
                return Err(Unproduced::refused("duplicate or derived emitted field"));
            }
        }
        self.emitted.rows.insert((table.get(), key), row);
        self.emission_failed = false;
        Ok(())
    }

    /// Puts `content` in field `aspect` of the row this evaluation emitted
    /// under `key`. The cell holds only the reference the blob store
    /// answers for `content`; the content itself reaches the store when
    /// the row lands, never the row, its settled set or a log record. A row not emitted
    /// here, or a field its image already holds, refuses.
    pub fn emit_blob(
        &mut self,
        table: TableId,
        key: InlineBytes,
        aspect: SchemaAspectId,
        content: InlineBytes,
    ) -> Result<(), Unproduced> {
        if self.emission_failed {
            return Err(Unproduced::refused("a previous emission failed"));
        }
        self.emission_failed = true;
        let blob = crate::pages::blob_ref(content.as_bytes());
        let Some(row) = self.emitted.rows.get_mut(&(table.get(), key)) else {
            return Err(Unproduced::refused("a blob for a row not emitted here"));
        };
        if self.schema.produces(aspect)
            || row.insert(aspect.get(), vec![Value::blob(blob)]).is_some()
        {
            return Err(Unproduced::refused("duplicate or derived emitted field"));
        }
        self.emitted.blobs.0.insert(blob, Some(content));
        self.emission_failed = false;
        Ok(())
    }

    pub fn shares_class(&self, table: TableId) -> bool {
        self.schema.in_disclosure_class(table)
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
        let relation = self
            .schema
            .relation(kind)
            .map_err(|_| Unproduced::refused("unknown link"))?;
        let (a, b) = (relation.from(), relation.to());
        if self.schema.link_emitter(kind) != Some(self.output) {
            return Err(Unproduced::refused("undeclared emitted link"));
        }
        for (table, endpoint) in [(a, &from), (b, &to)] {
            let valid = match endpoint {
                EmittedEndpoint::Local(k) => {
                    self.emitted.rows.contains_key(&(table.get(), k.clone()))
                }
                EmittedEndpoint::Live(id) => id.table() == table && self.exists(*id)?,
            };
            if !valid {
                return Err(Unproduced::refused("unavailable emitted endpoint"));
            }
        }
        if !self.emitted.links.insert((kind, (from, to))) {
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
        self.plan(table, key, PlannedName::Birth(scheme, occurrence))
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

//! What a join of two indexes may read, checked as the schema is built.
//! Open fields decide a pair. A restricted one reaches the payload alone.

use std::collections::BTreeSet;
use std::sync::Arc;

use worth_authz::FieldPolicy;
use worth_id::{EntityId, SchemaAspectId, TableId};

use super::{Catalog, DerivedDecl, DerivedOutput, DerivedReads, Unproduced};
use crate::Error;

/// One joined index and what the engine reads of its rows.
// v2-guard: plain-data
#[derive(Clone, Debug)]
pub struct PairEnd {
    pub table: TableId,
    pub index: SchemaAspectId,
    /// The fields its entries are placed by.
    pub keys: Vec<SchemaAspectId>,
    /// Present on an undecided row, where a producer settles these rows.
    pub status: Option<SchemaAspectId>,
}

impl PairEnd {
    fn joined(&self) -> impl Iterator<Item = &SchemaAspectId> {
        std::iter::once(&self.index).chain(&self.keys)
    }

    pub(super) fn reads(&self, aspect: SchemaAspectId) -> bool {
        self.keys.contains(&aspect) || self.status == Some(aspect)
    }
}

/// Structural join inputs bound to a witnessed writer at open. They are
/// part of recovery identity.
// v2-guard: plain-data
#[derive(Clone, Debug)]
pub struct PairInputs {
    pub version: u32,
    pub row_version: u16,
    /// The bits of the clearance pad.
    pub pad: Option<u64>,
    pub ends: [PairEnd; 2],
    /// The aspects of the row that name its ends.
    pub sides: [SchemaAspectId; 2],
    pub fields: BTreeSet<SchemaAspectId>,
    pub detail: BTreeSet<SchemaAspectId>,
    pub payload: Option<SchemaAspectId>,
}

impl DerivedDecl {
    #[must_use]
    pub fn pairs(mut self, inputs: PairInputs) -> Self {
        self.pairs = Some(Arc::new(inputs));
        self.witnessed_rows().reads_indexes()
    }

    pub fn pair_inputs(&self) -> Option<&PairInputs> {
        self.pairs.as_deref()
    }

    pub fn has_children(&self) -> bool {
        self.child_producer.is_some()
    }

    #[must_use]
    pub fn with_children(
        mut self,
        child: impl for<'r, 'g> Fn(
                &mut DerivedReads<'r, 'g>,
                EntityId,
                &[u8],
                &[u8],
            ) -> Result<DerivedOutput, Unproduced>
            + Send
            + Sync
            + 'static,
    ) -> Self {
        self.child_producer = Some(Arc::new(child));
        self
    }

    /// Hears each canonical evaluation of a keyed child: its key, whether its
    /// output came out equal, and how many reads it repeated unchanged.
    #[must_use]
    pub fn on_child_settled(
        mut self,
        hook: impl Fn(&[u8], bool, u64) + Send + Sync + 'static,
    ) -> Self {
        self.on_child_settled = Some(Arc::new(hook));
        self
    }

    #[must_use]
    pub fn on_retract(mut self, hook: impl Fn(u64) + Send + Sync + 'static) -> Self {
        self.on_retract = Some(Arc::new(hook));
        self
    }
}

impl PairInputs {
    /// Every table whose rows a pair is computed from.
    pub(super) fn tables(&self, catalog: &Catalog) -> Result<BTreeSet<TableId>, Error> {
        let mut tables: BTreeSet<_> = self.ends.iter().map(|end| end.table).collect();
        for field in self.fields.iter().chain(&self.detail) {
            let decl = catalog.aspects.get(field);
            tables.insert(decl.ok_or(Error::UnknownAspect(*field))?.table());
        }
        Ok(tables)
    }

    pub(super) fn admit(&self, catalog: &Catalog) -> Result<(), Error> {
        let mut open = (self.ends.iter().flat_map(PairEnd::joined))
            .chain(&self.fields)
            .chain(&self.sides);
        let payload = match self.payload.map(|at| policies(catalog, at)).transpose()? {
            Some(&[policy]) => uniform(catalog, &mut self.detail.iter(), policy)?,
            Some(_) => false,
            None => self.detail.is_empty(),
        };
        if !payload || !uniform(catalog, &mut open, FieldPolicy::Open)? {
            return Err(Error::Schema(
                "a pair is decided by open fields and its payload by one policy",
            ));
        }
        let indexed = |end: &PairEnd| catalog.indexes.iter().any(|i| i.aspect() == end.index);
        match self.ends.iter().all(indexed) {
            true => Ok(()),
            false => Err(Error::Schema("a pair joins two indexes")),
        }
    }
}

impl PairInputs {
    /// Binds a home to the rows, fields and clearance this join settles by.
    pub fn bind(&self, hash: worth_id::Derivation) -> worth_id::Derivation {
        let mut hash = hash
            .fixed(b"pair-inputs")
            .fixed(&self.version.to_le_bytes())
            .fixed(&self.row_version.to_le_bytes())
            .fixed(&[u8::from(self.pad.is_some())])
            .u64(self.pad.unwrap_or_default());
        for end in &self.ends {
            hash = hash.fixed(&end.table.get().to_le_bytes());
            hash = listed(hash, end.joined());
        }
        hash = listed(hash, &self.sides);
        for fields in [&self.fields, &self.detail] {
            hash = listed(hash, fields);
        }
        listed(hash, &self.payload)
    }
}

fn listed<'a>(
    hash: worth_id::Derivation,
    aspects: impl IntoIterator<Item = &'a SchemaAspectId>,
) -> worth_id::Derivation {
    let aspects: Vec<_> = aspects.into_iter().collect();
    let hash = hash.u64(worth_id::usize_to_u64(aspects.len()));
    aspects
        .into_iter()
        .fold(hash, |hash, at| hash.fixed(&at.get().to_le_bytes()))
}

fn policies(catalog: &Catalog, aspect: SchemaAspectId) -> Result<&[FieldPolicy], Error> {
    let decl = catalog.aspects.get(&aspect);
    Ok(decl.ok_or(Error::UnknownAspect(aspect))?.policies())
}

fn uniform(
    catalog: &Catalog,
    aspects: &mut dyn Iterator<Item = &SchemaAspectId>,
    policy: FieldPolicy,
) -> Result<bool, Error> {
    for &aspect in aspects {
        if policies(catalog, aspect)?
            .iter()
            .any(|&found| found != policy)
        {
            return Ok(false);
        }
    }
    Ok(true)
}

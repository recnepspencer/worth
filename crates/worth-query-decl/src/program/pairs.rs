//! Whether two entries meet depends only on open fields the engine can
//! always read, so a join that would hide an undecided input is refused.
use std::collections::BTreeSet;

use super::assemble::Catalog;
use crate::{
    decl::IndexDecl, decl::IndexKind, decl::RowScope, program::PairDecl, program::SettledDecl,
    program::SettledKey, row::FieldDecl, row::FieldId, Error,
};
use worth_authz::FieldPolicy;

pub(super) fn check(catalog: &Catalog<'_>) -> Result<(), Error> {
    catalog
        .parts
        .pair_producers
        .iter()
        .try_for_each(|pair| Join { catalog, pair }.check())?;
    acyclic(catalog)
}

struct Join<'a> {
    catalog: &'a Catalog<'a>,
    pair: &'a PairDecl,
}

/// The key fields two entries meet by, and the box, if they meet by one.
type Meeting<'a> = (Vec<(u16, &'a FieldDecl)>, Option<&'a FieldDecl>);

impl Join<'_> {
    fn invalid(&self, why: &'static str) -> Error {
        Error::invalid(self.pair.name(), why)
    }

    fn check(&self) -> Result<(), Error> {
        let pair = self.pair;
        let SettledKey::Pair { left, right } = pair.row.key() else {
            return Err(self.invalid("a pair producer settles a row keyed by both ends"));
        };
        if !self.catalog.parts.settled.contains(&pair.row) || left == right {
            return Err(self.invalid("a pair producer settles a declared row keyed by both ends"));
        }
        for (field, index) in [(left, &pair.left), (right, &pair.right)] {
            let shape = self.field(FieldId::new(pair.row.name(), field))?.shape();
            if shape.target() != Some(index.on())
                || shape.is_optional()
                || shape.policy() != FieldPolicy::Open
            {
                return Err(self.invalid("a pair names each end by an open reference"));
            }
        }
        self.meets()?;
        self.discloses()?;
        for input in pair.linked {
            if !self.catalog.parts.relations.contains(input.relation())
                || input.back().is_some()
                || input.keyed_child().is_some()
                || input.field().row() != input.end()
                || !self.field(input.field())?.is_public_projection()
            {
                return Err(self.invalid("a pair link requires a released projection"));
            }
        }
        Ok(())
    }

    /// The branch or settled row field `id` names.
    fn field(&self, id: FieldId) -> Result<&'static FieldDecl, Error> {
        let parts = self.catalog.parts;
        let fields = match parts.settled.iter().find(|row| row.name() == id.row()) {
            Some(row) => row.layout().field_decls(),
            None => {
                let entity = self.catalog.entity(self.pair.name(), id.row())?;
                if entity.scope() != RowScope::Branch {
                    return Err(self.invalid("pairs read only branch rows"));
                }
                entity.field_decls()
            }
        };
        fields
            .get(id.index())
            .ok_or_else(|| self.invalid("unknown pair field"))
    }

    fn meets(&self) -> Result<(), Error> {
        let pair = self.pair;
        let (left, left_box) = self.meeting(&pair.left)?;
        let (right, right_box) = self.meeting(&pair.right)?;
        let axes = |area: Option<&FieldDecl>| area.and_then(|f| f.shape().spatial_dimensions());
        // A row whose optional reference is empty is placed nowhere.
        let refers = |a: &FieldDecl, b: &FieldDecl| {
            a.shape().target().is_some() && a.shape().target() == b.shape().target()
        };
        let same = left.len() == right.len()
            && (left.iter().zip(&right))
                .all(|((_, a), (_, b))| a.identity() == b.identity() || refers(a, b))
            && axes(left_box) == axes(right_box);
        if !same {
            return Err(self.invalid(
                "a join needs two spatial indexes with equal partitions or two ordered indexes with equal keys",
            ));
        }
        if pair.joins_itself() && pair.left != pair.right {
            return Err(self.invalid("rows of one kind join through one index"));
        }
        match pair.pad {
            Some(_) if left_box.is_none() => {
                Err(self.invalid("only a join of boxes has a clearance pad"))
            }
            Some(pad) if !pad.is_finite() || pad < 0.0 => {
                Err(self.invalid("a clearance pad is finite and not negative"))
            }
            Some(_) | None => Ok(()),
        }
    }

    fn meeting(&self, index: &IndexDecl) -> Result<Meeting<'static>, Error> {
        if !self.catalog.parts.indexes.contains(index) {
            return Err(self.invalid("a pair joins declared indexes"));
        }
        let open = |field: u16| {
            let decl = self.field(FieldId::new(index.on(), field))?;
            if decl.shape().policy() != FieldPolicy::Open {
                return Err(self.invalid("join and partition fields must be open"));
            }
            Ok((field, decl))
        };
        let (keys, area) = match index.kind() {
            IndexKind::Ordered { fields } => {
                let keys = fields.iter().map(|&field| open(field));
                (keys.collect::<Result<Vec<_>, _>>()?, None)
            }
            IndexKind::Spatial { field, partition } => {
                let key = partition.map(open).transpose()?;
                (key.into_iter().collect(), Some(open(field)?.1))
            }
            IndexKind::Interval { .. }
            | IndexKind::Bm25 { .. }
            | IndexKind::Each { .. }
            | IndexKind::Postings { .. } => {
                return Err(self.invalid("a pair joins spatial or ordered indexes"))
            }
        };
        let mut settled = self.catalog.parts.settled.iter();
        if let Some(row) = settled.find(|row| row.name() == index.on())
            && (keys.is_empty() || keys.iter().any(|&(field, _)| row.side(field).is_none()))
        {
            return Err(self.invalid(
                "a settled end is partitioned or keyed by the fields it has while undecided",
            ));
        }
        Ok((keys, area))
    }

    /// Open inputs decide the row. Restricted ones reach one field of the
    /// same policy and nothing else.
    fn discloses(&self) -> Result<(), Error> {
        let pair = self.pair;
        for &read in pair.reads {
            if self.field(read)?.shape().policy() != FieldPolicy::Open {
                return Err(self.invalid("only the `detail` set names a restricted field"));
            }
        }
        let fields = pair.row.layout().field_decls();
        let mut restricted = (0..).zip(fields).filter_map(|(at, field)| {
            let policy = field.shape().policy();
            (policy != FieldPolicy::Open).then_some((at, policy))
        });
        let payload = match (restricted.next(), restricted.next()) {
            (None, _) => None,
            (Some((at, policy)), None) if pair.row.detail() == Some(at) => Some(policy),
            _ => return Err(self.invalid("a settled row has one restricted payload")),
        };
        for &read in pair.detail_reads {
            if Some(self.field(read)?.shape().policy()) != payload && !pair.reads.contains(&read) {
                return Err(self.invalid("a detail input and the payload have one policy"));
            }
        }
        Ok(())
    }
}

/// Paths read only authored rows, so only pairs can close a cycle.
fn acyclic(catalog: &Catalog<'_>) -> Result<(), Error> {
    let pairs = catalog.parts.pair_producers;
    let mut settled = BTreeSet::new();
    while settled.len() < pairs.len() {
        let unsettled = |row: &str| {
            let mut waiting = pairs.iter().filter(|p| !settled.contains(p.name()));
            waiting.any(|p| p.row.name() == row)
        };
        let ready: Vec<_> = pairs
            .iter()
            .filter(|p| !settled.contains(p.name()))
            .filter(|p| {
                let reads = p
                    .reads
                    .iter()
                    .chain(p.detail_reads)
                    .map(|field| field.row());
                let links = p.linked.iter().map(|input| input.end());
                let mut inputs = [p.left.on(), p.right.on()]
                    .into_iter()
                    .chain(reads)
                    .chain(links);
                !inputs.any(unsettled)
            })
            .map(PairDecl::name)
            .collect();
        if ready.is_empty() {
            let stuck = pairs.iter().find(|p| !settled.contains(p.name()));
            let name = stuck.map_or("pair_producers", PairDecl::name);
            return Err(Error::invalid(name, "settled producers form a cycle"));
        }
        settled.extend(ready);
    }
    Ok(())
}

/// How many producers settle `row`.
pub(super) fn producers(catalog: &Catalog<'_>, row: &SettledDecl) -> usize {
    let paths = catalog.parts.path_producers.iter().map(|path| path.row);
    let pairs = catalog.parts.pair_producers.iter().map(|pair| pair.row);
    paths.chain(pairs).filter(|made| made == row).count()
}

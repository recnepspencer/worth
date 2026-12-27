//! What pages of settled rows report beside their hits: the canonical reason
//! stored with an undecided row, and where its producer's inputs come from. Callback text
//! always carries its own tag, including text that names a structural gap.
use std::collections::BTreeMap;

use worth_authz::FieldPolicy;
use worth_id::{SchemaAspectId, TableId};
use worth_query_decl::{IndexDecl, IndexKind, ProgramParts, SettledDecl, SettledKey};
use worth_relational::{AspectDecl, IndexDecl as IndexRow, SchemaBuilder};

use super::{aspect_id, EntityLayout};
use crate::Error;

/// Why a settled row has no value.
#[derive(Debug, Clone, Eq, PartialEq)]
pub enum UndecidedReason {
    Refused(String),
    Ancestor,
    Input,
    Cycle,
    TooDeep,
    MissingTerminal,
}

impl UndecidedReason {
    pub(crate) fn stored(self) -> String {
        match self {
            Self::Refused(reason) => format!("refused:{reason}"),
            Self::Ancestor => "ancestor".into(),
            Self::Input => "input".into(),
            Self::Cycle => "cycle".into(),
            Self::TooDeep => "depth".into(),
            Self::MissingTerminal => "missing-terminal".into(),
        }
    }

    pub(crate) fn decode(reason: &str) -> Option<Self> {
        Some(match reason {
            "ancestor" => Self::Ancestor,
            "input" => Self::Input,
            "cycle" => Self::Cycle,
            "depth" => Self::TooDeep,
            "missing-terminal" => Self::MissingTerminal,
            text => Self::Refused(text.strip_prefix("refused:")?.to_owned()),
        })
    }
}

/// The rows one producer settles, and what it takes to tell a reader which
/// of them it could not decide.
pub(crate) struct Settling {
    pub(crate) producer: &'static str,
    pub(crate) table: TableId,
    pub(crate) row: &'static str,
    /// The key fields the engine fills: a root and any terminal, or both ends of a pair.
    pub(crate) sides: Vec<SchemaAspectId>,
    /// Both ends of a pair, in the order of `sides`; none for a path.
    pub(crate) ends: Vec<End>,
}

/// One joined end of a pair.
pub(crate) struct End {
    pub(crate) table: TableId,
    /// Every field its entries are matched by, in the order of the index,
    /// with where that field stands in the key of a settled end.
    pub(crate) keys: Vec<(SchemaAspectId, Option<usize>)>,
    pub(crate) index: &'static str,
}

impl Settling {
    pub(crate) fn status(&self) -> SchemaAspectId {
        status_id(self.producer)
    }

    /// The posting of undecided rows by one side of their key.
    pub(crate) fn gap(&self, side: usize) -> SchemaAspectId {
        gap_id(self.producer, side)
    }
}

impl super::Lowered {
    /// What the settled producer `name` writes.
    pub(crate) fn settled_by(&self, name: &'static str) -> Result<&Settling, Error> {
        let by = self.settling.values().find(|by| by.producer == name);
        by.ok_or(Error::Undeclared { name })
    }
}

type Layouts = BTreeMap<TableId, EntityLayout>;

/// Every settled producer of `parts`, by the table of its rows.
pub(super) fn settling(
    parts: &ProgramParts,
    layouts: &Layouts,
) -> Result<BTreeMap<TableId, Settling>, Error> {
    let settled = |producer, row: &SettledDecl, ends| {
        let table = row.layout().table();
        let layout = layout_of(layouts, row.name())?;
        let sides = match row.key() {
            SettledKey::Path { root, terminal } => std::iter::once(root).chain(terminal).collect(),
            SettledKey::Pair { left, right } => vec![left, right],
        };
        let sides = sides.into_iter().map(|at| layout.aspect_of(at.into()));
        let sides = sides.collect::<Result<_, _>>()?;
        let row = row.name();
        Ok::<_, Error>((
            table,
            Settling {
                producer,
                table,
                row,
                sides,
                ends,
            },
        ))
    };
    let paths = (parts.path_producers.iter()).map(|p| settled(p.name(), &p.row, Vec::new()));
    let pairs = parts.pair_producers.iter().map(|pair| {
        let ends = [&pair.left, &pair.right].map(|index| end(parts, layouts, index));
        let ends = ends.into_iter().collect::<Result<_, _>>()?;
        settled(pair.name(), &pair.row, ends)
    });
    paths.chain(pairs).collect()
}

fn layout_of<'l>(layouts: &'l Layouts, name: &'static str) -> Result<&'l EntityLayout, Error> {
    let layout = layouts.get(&TableId::derive(name));
    layout.ok_or(Error::Undeclared { name })
}

fn end(parts: &ProgramParts, layouts: &Layouts, index: &IndexDecl) -> Result<End, Error> {
    let layout = layout_of(layouts, index.on())?;
    let keys = match index.kind() {
        IndexKind::Ordered { fields } => fields.to_vec(),
        IndexKind::Spatial { partition, .. } => partition.into_iter().collect(),
        IndexKind::GroupSum { .. }
        | IndexKind::Interval { .. }
        | IndexKind::Bm25 { .. }
        | IndexKind::Each { .. }
        | IndexKind::Postings { .. } => Vec::new(),
    };
    let row = parts.settled.iter().find(|row| row.name() == index.on());
    let keys = keys.into_iter().map(|at| {
        let side = row.and_then(|row| row.side(at)).map(usize::from);
        Ok((layout.aspect_of(at.into())?, side))
    });
    Ok(End {
        table: layout.table,
        keys: keys.collect::<Result<_, Error>>()?,
        index: index.name(),
    })
}

/// Only gaps carry a posting. The status and its key share the row's
/// witnessed identity, so neither an index nor a status read bypasses
/// disclosure. Pairs are also found by either end, through an index the
/// program may already declare.
pub(super) fn install(
    mut builder: SchemaBuilder,
    settling: &Settling,
    declared: &[IndexDecl],
    layouts: &Layouts,
) -> Result<SchemaBuilder, Error> {
    let layout = layout_of(layouts, settling.row)?;
    let ordered = |aspect| IndexRow::Ordered { aspect, field: 0 };
    for (side, &key) in settling.sides.iter().enumerate() {
        let gap = settling.gap(side);
        builder = builder
            .aspect(AspectDecl::field(gap, settling.table, FieldPolicy::Open))
            .index(ordered(gap));
        let found = declared.iter().any(|index| {
            let leads = |fields: &[u16]| {
                let first = fields.first().map(|&at| layout.aspect_of(at.into()));
                matches!(first, Some(Ok(first)) if first == key)
            };
            index.on() == settling.row
                && matches!(index.kind(), IndexKind::Ordered { fields } if leads(fields))
        });
        if !settling.ends.is_empty() && !found {
            builder = builder.index(ordered(key));
        }
    }
    let status = AspectDecl::fields(settling.status(), settling.table, &[FieldPolicy::Open; 2]);
    Ok(builder.aspect(status))
}

pub(crate) fn status_id(producer: &str) -> SchemaAspectId {
    aspect_id(producer, "status", 0)
}
pub(crate) fn gap_id(producer: &str, side: usize) -> SchemaAspectId {
    aspect_id(producer, "gap", side)
}

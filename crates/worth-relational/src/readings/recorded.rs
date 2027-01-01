//! Canonical observations, independent of the lifetime of child values.
use crate::{FieldSelection, RowKey, Scope, SystemCluster, PRESENCE};
use std::collections::{BTreeMap, BTreeSet};
use worth_id::{EntityId, SchemaAspectId, TableId};

mod fence;
mod names;
mod page;
pub use page::PageRoutes;
pub(super) use page::Route;

type Aspects = BTreeSet<SchemaAspectId>;
type Name = &'static str;

// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct RecipeStamp {
    pub name: Name,
    pub version: u32,
    pub output: (Name, u32),
    pub schema: u64,
}

impl RecipeStamp {
    pub const MAX_QUESTION_BYTES: usize = 4096;

    /// Installed questions inhabit a separate key space from callback readings.
    pub fn question_key(self, question: &worth_value::RawBytes) -> [u8; 32] {
        worth_id::Derivation::new(worth_id::Domain::Memo)
            .fixed(b"\xffasked")
            .framed(self.name.as_bytes())
            .u64(self.version.into())
            .framed(self.output.0.as_bytes())
            .u64(self.output.1.into())
            .u64(self.schema)
            .framed(question.as_bytes())
            .finish()
    }
}

/// One disclosed observation, including negative reads.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum RecordedRead {
    Asked {
        recipe: RecipeStamp,
        question: worth_value::RawBytes,
        answer_digest: [u8; 32],
    },
    Resolution(
        worth_value::PersistentNameId,
        crate::naming::ResolutionSelection,
    ),
    HeldName(EntityId),
    Lineage(worth_value::PersistentNameId, u32),
    /// Reverse postings are observed even when no ask is disclosed.
    Witness {
        subject: EntityId,
        table: TableId,
        selected: bool,
    },
    /// Membership includes undisclosed contributors, unlike a query.
    Group {
        table: TableId,
        aspect: SchemaAspectId,
        owner: EntityId,
        key: Vec<u8>,
    },
    Row {
        row: EntityId,
        aspects: FieldSelection,
    },
    Neighbours {
        relation: u32,
        owner: EntityId,
        incoming: bool,
        limit: usize,
    },
    NeighbourBatch {
        relation: u32,
        sources: Vec<EntityId>,
        incoming: bool,
        limit: usize,
        projected: FieldSelection,
        target: TableId,
    },
    Output {
        producer: Name,
        row: EntityId,
        aspect: SchemaAspectId,
    },
    Area {
        aspect: SchemaAspectId,
        partition: Vec<u8>,
        corners: crate::regions::CornerBits,
        index: Name,
        table: TableId,
        operands: Vec<u8>,
        projected: FieldSelection,
    },
    Query {
        selector: Name,
        table: TableId,
        operands: Vec<u8>,
        projected: FieldSelection,
    },
    Coverage {
        producer: Name,
        partition: Option<(usize, EntityId)>,
        routes: PageRoutes,
    },
    Index {
        index: Name,
        table: TableId,
        projected: FieldSelection,
    },
    Table {
        table: TableId,
        aspects: FieldSelection,
        outputs: Aspects,
    },
    Relation {
        relation: u32,
    },
    /// The settled pairs of one end, with the coverage of their page.
    Pairs {
        producer: Name,
        routes: PageRoutes,
        operands: Vec<u8>,
    },
}

mod session;
pub use session::ReadSession;
pub struct RecordedReads {
    coarse: BTreeSet<Category>,
    reads: Vec<RecordedRead>,
    recipes: BTreeSet<RecipeStamp>,
    units: usize,
}
impl RecordedReads {
    /// Whether it was given answers of its own, which its direct reads
    /// alone cannot settle.
    pub fn asked(&self) -> bool {
        let asked = |read: &RecordedRead| matches!(read, RecordedRead::Asked { .. });
        self.reads.iter().any(asked)
    }

    /// Whether it was given an answer of `recipe`.
    pub(crate) fn asks(&self, recipe: &RecipeStamp) -> bool {
        let given = |read: &RecordedRead| matches!(read, RecordedRead::Asked { recipe: of, .. } if of == recipe);
        self.reads.iter().any(given)
    }

    /// Whether it depends on every line of some relation.
    pub(super) fn whole_relation(&self) -> bool {
        let whole = |read: &RecordedRead| matches!(read, RecordedRead::Relation { .. });
        self.reads.iter().any(whole)
    }

    /// Categories already widened, inherited when a parent includes these reads.
    pub fn coarsening(&self) -> u8 {
        self.coarse
            .iter()
            .fold(0, |mask, category| mask | category.bit())
    }
    /// Restore the writer's category choices without widening its exact reads.
    pub fn with_coarsening(mut self, mask: u8) -> Option<Self> {
        self.coarse = Category::ALL
            .into_iter()
            .filter(|c| mask & c.bit() != 0)
            .collect();
        (self.coarsening() == mask).then_some(self)
    }
    // A moved witness regrounds its rows and crosses their postings. Pair operands
    // let the host compare the entire disclosed page, including its gaps.
    // Coarsened coverage lacks those operands and keeps the epoch fence.
    pub(super) fn compares_placements(&self) -> bool {
        !self.reads.is_empty()
            && self.reads.iter().all(|r| {
                matches!(
                    r,
                    RecordedRead::Resolution(..)
                        | RecordedRead::HeldName(_)
                        | RecordedRead::Lineage(..)
                        | RecordedRead::Pairs { .. }
                )
            })
    }
    /// Exact names and pair pages can be compared directly across placement
    /// changes. Other observations retain the graph's epoch fence.
    pub fn can_compare(&self, old: &crate::ReadView, new: &crate::ReadView) -> bool {
        old.relation_epoch() == new.relation_epoch() || self.compares_placements()
    }
    /// Whether a later head can change what an older commit answers here.
    /// Only a row disclosed by its witnesses is judged where the head has
    /// them, and no relation may name one. Names, settled pages and asked
    /// questions lead to rows their reads do not state, so those always count.
    pub(super) fn follow_head(&self, schema: &crate::Schema) -> bool {
        schema.has_witnessed_rows()
            && self.reads.iter().any(|read| match read {
                RecordedRead::Row { row, .. } | RecordedRead::Output { row, .. } => {
                    schema.witnessed(row.table())
                }
                RecordedRead::Witness { .. } => true,
                RecordedRead::Group { table, .. }
                | RecordedRead::Table { table, .. }
                | RecordedRead::Index { table, .. }
                | RecordedRead::Area { table, .. }
                | RecordedRead::Query { table, .. } => schema.witnessed(*table),
                RecordedRead::Neighbours { .. }
                | RecordedRead::NeighbourBatch { .. }
                | RecordedRead::Relation { .. } => false,
                RecordedRead::Asked { .. }
                | RecordedRead::Resolution(..)
                | RecordedRead::HeldName(_)
                | RecordedRead::Lineage(..)
                | RecordedRead::Coverage { .. }
                | RecordedRead::Pairs { .. } => true,
            })
    }
    pub fn reads(&self) -> &[RecordedRead] {
        &self.reads
    }
    pub fn recipes(&self) -> &BTreeSet<RecipeStamp> {
        &self.recipes
    }
    pub fn units(&self) -> usize {
        self.units
    }
    pub(super) fn routes(&self) -> BTreeMap<RowKey, Vec<usize>> {
        let mut routes = BTreeMap::new();
        for (i, read) in self.reads.iter().enumerate() {
            read.route(|key| routes.entry(key).or_insert_with(Vec::new).push(i));
        }
        routes
    }
}

#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
enum Category {
    Rows,
    Edges,
    Areas,
    Queries,
    Coverage,
}
impl Category {
    const ALL: [Self; 5] = [
        Self::Rows,
        Self::Edges,
        Self::Areas,
        Self::Queries,
        Self::Coverage,
    ];
    fn bit(self) -> u8 {
        match self {
            Self::Rows => 1,
            Self::Edges => 2,
            Self::Areas => 4,
            Self::Queries => 8,
            Self::Coverage => 16,
        }
    }
}
fn selection_units(fields: &FieldSelection, outputs: usize) -> usize {
    (24 + fields.bytes() + 4 * outputs).div_ceil(64)
}

impl RecordedRead {
    pub fn units(&self) -> usize {
        let bytes = match self {
            Self::Asked { question, .. } => return 2 + question.len().div_ceil(64),
            Self::HeldName(_) => 16,
            Self::Lineage(..) => 36,
            Self::Witness { .. } => 24,
            Self::Group { key, .. } => 32 + key.len(),
            Self::Resolution(_, selection) => {
                32 + match selection {
                    crate::naming::ResolutionSelection::BoundedByCarriers(ids) => 16 * ids.len(),
                    crate::naming::ResolutionSelection::TypedSide {
                        context, column, ..
                    } => context.len() + column.len(),
                    crate::naming::ResolutionSelection::Exact
                    | crate::naming::ResolutionSelection::AllDescendants
                    | crate::naming::ResolutionSelection::KeepSide(_) => 8,
                }
            }
            Self::Row { aspects, .. }
            | Self::Index {
                projected: aspects, ..
            } => return selection_units(aspects, 0),
            Self::Table {
                aspects, outputs, ..
            } => return selection_units(aspects, outputs.len()),
            Self::NeighbourBatch {
                sources, projected, ..
            } => 24 + 16 * sources.len() + projected.bytes(),
            Self::Area {
                operands,
                projected,
                ..
            }
            | Self::Query {
                operands,
                projected,
                ..
            } => 16 + operands.len() + projected.bytes(),
            Self::Coverage {
                partition, routes, ..
            } => 16 + usize::from(partition.is_some()) * 24 + routes.bytes(),
            Self::Pairs {
                operands, routes, ..
            } => 16 + operands.len() + routes.bytes(),
            Self::Output { .. } | Self::Neighbours { .. } | Self::Relation { .. } => 32,
        };
        bytes.div_ceil(64)
    }
    fn category(&self) -> Option<Category> {
        match self {
            Self::Row { .. } => Some(Category::Rows),
            Self::Neighbours { .. } | Self::NeighbourBatch { .. } => Some(Category::Edges),
            Self::Area { .. } => Some(Category::Areas),
            Self::Query { .. } => Some(Category::Queries),
            Self::Coverage {
                partition: Some(_), ..
            }
            | Self::Pairs { .. } => Some(Category::Coverage),
            Self::Witness { .. }
            | Self::Group { .. }
            | Self::Asked { .. }
            | Self::Output { .. }
            | Self::Resolution(..)
            | Self::HeldName(_)
            | Self::Lineage(..)
            | Self::Coverage {
                partition: None, ..
            }
            | Self::Table { .. }
            | Self::Relation { .. }
            | Self::Index { .. } => None,
        }
    }
    fn coarsen(self, mut emit: impl FnMut(Self)) {
        let table_read = |table, aspects| Self::Table {
            table,
            aspects,
            outputs: Aspects::new(),
        };
        match self {
            Self::Row { row, aspects } => emit(table_read(row.table(), aspects)),
            Self::Neighbours { relation, .. } => emit(Self::Relation { relation }),
            Self::NeighbourBatch {
                relation,
                target,
                projected,
                ..
            } => {
                emit(Self::Relation { relation });
                emit(table_read(target, projected));
            }
            Self::Area {
                index,
                table,
                projected,
                ..
            } => emit(Self::Index {
                index,
                table,
                projected,
            }),
            Self::Query {
                table, projected, ..
            } => emit(table_read(table, projected)),
            Self::Coverage {
                producer, routes, ..
            }
            | Self::Pairs {
                producer, routes, ..
            } => {
                emit(Self::Coverage {
                    producer,
                    partition: None,
                    routes: routes.widen(),
                });
            }
            Self::Witness { .. }
            | Self::Group { .. }
            | Self::Asked { .. }
            | Self::Output { .. }
            | Self::Resolution(..)
            | Self::HeldName(_)
            | Self::Lineage(..)
            | Self::Table { .. }
            | Self::Index { .. }
            | Self::Relation { .. } => emit(self),
        }
    }
    fn route(&self, mut post: impl FnMut(RowKey)) {
        match self {
            Self::Witness {
                subject,
                table,
                selected,
            } => {
                // Standing includes intervening changes, even if undone.
                if *selected {
                    post(revision());
                }
                post(witness(*subject, *table));
                post(whole(None, *table));
            }
            // Group membership, order and leaf values are independent
            // source aspects. A hidden insertion changes a known total.
            Self::Group { table, .. } => post(whole(None, *table)),
            Self::Row { row, aspects } => columns(Some(*row), row.table(), aspects, post),
            Self::Output { row, aspect, .. } => {
                post(field(Some(*row), row.table(), PRESENCE));
                post(field(Some(*row), row.table(), *aspect));
            }
            Self::Resolution(..) | Self::HeldName(_) | Self::Lineage(..) => post(names()),
            Self::Asked { .. } | Self::Area { .. } => {}
            Self::Query {
                table, projected, ..
            }
            | Self::Index {
                table, projected, ..
            } => columns(None, *table, projected, post),
            Self::Table {
                table,
                aspects,
                outputs,
            } => {
                columns(None, *table, aspects, &mut post);
                for &aspect in outputs {
                    post(field(None, *table, aspect));
                }
            }
            Self::Relation { relation } => post(edge(*relation, None)),
            Self::Neighbours {
                relation,
                owner,
                incoming,
                ..
            } => post(edge(*relation, Some((*owner, *incoming)))),
            Self::NeighbourBatch {
                relation,
                sources,
                incoming,
                ..
            } => {
                for owner in sources {
                    post(edge(*relation, Some((*owner, *incoming))));
                }
            }
            Self::Coverage {
                partition, routes, ..
            } => routes.route(partition.is_none(), post),
            Self::Pairs { routes, .. } => routes.route(false, post),
        }
    }
}

mod routing;
pub(super) use routing::changed;
use routing::*;

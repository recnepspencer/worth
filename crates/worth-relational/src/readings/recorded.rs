//! Canonical observations, independent of the lifetime of child values.
use crate::{RowKey, Scope, SystemCluster, PRESENCE};
use std::collections::{BTreeMap, BTreeSet};
use worth_id::{EntityId, SchemaAspectId, TableId};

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

/// An empty column set requests the whole row.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum RecordedRead {
    Resolution(
        worth_value::PersistentNameId,
        crate::naming::ResolutionSelection,
    ),
    HeldName(EntityId),
    Row {
        row: EntityId,
        aspects: Aspects,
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
        projected: Aspects,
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
        projected: Aspects,
    },
    Query {
        selector: Name,
        table: TableId,
        operands: Vec<u8>,
        projected: Aspects,
    },
    Coverage {
        producer: Name,
        partition: Option<(usize, EntityId)>,
        routes: PageRoutes,
    },
    Index {
        index: Name,
        table: TableId,
        projected: Aspects,
    },
    Table {
        table: TableId,
        aspects: Aspects,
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
                        | RecordedRead::Pairs { .. }
                )
            })
    }
    /// Exact names and pair pages can be compared directly across placement
    /// changes. Other observations retain the graph's epoch fence.
    pub fn can_compare(&self, old: &crate::ReadView, new: &crate::ReadView) -> bool {
        old.relation_epoch() == new.relation_epoch() || self.compares_placements()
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
impl RecordedRead {
    pub fn units(&self) -> usize {
        let bytes = match self {
            Self::HeldName(_) => 16,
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
            | Self::Table { aspects, .. }
            | Self::Index {
                projected: aspects, ..
            } => 24 + 4 * aspects.len(),
            Self::NeighbourBatch {
                sources, projected, ..
            } => 24 + 16 * sources.len() + 4 * projected.len(),
            Self::Area {
                operands,
                projected,
                ..
            }
            | Self::Query {
                operands,
                projected,
                ..
            } => 16 + operands.len() + 4 * projected.len(),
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
            Self::Row { .. } | Self::Output { .. } => Some(Category::Rows),
            Self::Neighbours { .. } | Self::NeighbourBatch { .. } => Some(Category::Edges),
            Self::Area { .. } => Some(Category::Areas),
            Self::Query { .. } => Some(Category::Queries),
            Self::Coverage {
                partition: Some(_), ..
            }
            | Self::Pairs { .. } => Some(Category::Coverage),
            Self::Resolution(..)
            | Self::HeldName(_)
            | Self::Coverage {
                partition: None, ..
            }
            | Self::Table { .. }
            | Self::Relation { .. }
            | Self::Index { .. } => None,
        }
    }
    fn coarsen(self, tables: &mut BTreeMap<TableId, Aspects>, out: &mut BTreeSet<Self>) {
        let mut merge = |table, columns: Aspects| {
            tables
                .entry(table)
                .and_modify(|held| {
                    if columns.is_empty() {
                        held.clear();
                    } else if !held.is_empty() {
                        held.extend(&columns);
                    }
                })
                .or_insert(columns);
        };
        match self {
            Self::Row { row, aspects } => merge(row.table(), aspects),
            Self::Output { row, aspect, .. } => merge(row.table(), Aspects::from([aspect])),
            Self::Neighbours { relation, .. } => {
                out.insert(Self::Relation { relation });
            }
            Self::NeighbourBatch {
                relation,
                target,
                projected,
                ..
            } => {
                out.insert(Self::Relation { relation });
                merge(target, projected);
            }
            Self::Area {
                index,
                table,
                projected,
                ..
            } => {
                out.insert(Self::Index {
                    index,
                    table,
                    projected,
                });
            }
            Self::Query {
                table, projected, ..
            } => merge(table, projected),
            Self::Coverage {
                producer, routes, ..
            }
            | Self::Pairs {
                producer, routes, ..
            } => {
                out.insert(Self::Coverage {
                    producer,
                    partition: None,
                    routes: routes.widen(),
                });
            }
            Self::Resolution(..)
            | Self::HeldName(_)
            | Self::Table { .. }
            | Self::Index { .. }
            | Self::Relation { .. } => {
                out.insert(self);
            }
        }
    }
    fn route(&self, mut post: impl FnMut(RowKey)) {
        match self {
            Self::Row { row, aspects } => columns(Some(*row), row.table(), aspects, post),
            Self::Output { row, aspect, .. } => {
                columns(Some(*row), row.table(), &Aspects::from([*aspect]), post)
            }
            Self::Resolution(..) | Self::HeldName(_) => post(names()),
            Self::Area { .. } => {}
            Self::Query {
                table, projected, ..
            }
            | Self::Index {
                table, projected, ..
            }
            | Self::Table {
                table,
                aspects: projected,
            } => columns(None, *table, projected, post),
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

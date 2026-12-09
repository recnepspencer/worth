//! Lowering: a checked [`ProgramDecl`] becomes one relational schema under
//! the program's governed authorization, plus the layouts the front door
//! reads and writes typed rows through.

mod entity;
mod ids;
mod index;

use std::collections::BTreeMap;

use worth_authz::{Ability, FieldPolicy, RebacPolicy};
use worth_id::{SchemaAspectId, TableId};
use worth_query_decl::{
    ContinuityRule as DeclContinuity, DeleteRule as DeclDelete, GraphLaw, ProgramDecl,
    RelationDecl as DeclRelation, RowScope,
};
use worth_relational::{
    AspectDecl, ContinuityRule, DeleteRule, NamingScheme, RelationDecl, Schema,
};

pub(crate) use entity::EntityLayout;
pub(crate) use ids::{holds, name_id};
pub(crate) use index::{IndexPlan, LoweredIndex};

use crate::Error;

/// The reserved table of per-branch commit records.
pub(crate) const HISTORY_TABLE: &str = "worth.host.commit";

/// The host's commit record: who committed, when, what, onto which head,
/// and the branch's record sequence.
#[derive(Clone, Copy, Debug)]
pub(crate) struct HistoryLayout {
    pub(crate) table: TableId,
    pub(crate) aspect: SchemaAspectId,
}

impl HistoryLayout {
    pub(crate) const ACTOR: usize = 0;
    pub(crate) const AT: usize = 1;
    pub(crate) const SUMMARY: usize = 2;
    pub(crate) const PARENT: usize = 3;
    pub(crate) const SEQ: usize = 4;
}

/// A program lowered onto the relational spine.
pub(crate) struct Lowered {
    pub(crate) schema: Schema,
    layouts: BTreeMap<&'static str, EntityLayout>,
    relations: BTreeMap<&'static str, u32>,
    indexes: BTreeMap<&'static str, LoweredIndex>,
    schemes: BTreeMap<&'static str, u32>,
    pub(crate) history: HistoryLayout,
}

impl Lowered {
    /// Lowers `program` under `policy`, the program's authorization with
    /// every declared conflict-of-interest rule (`ProgramDecl::governed`).
    pub(crate) fn lower(
        program: &ProgramDecl,
        policy: RebacPolicy,
        transitions: Option<Ability>,
    ) -> Result<Self, Error> {
        let mut builder = Schema::builder().policy(policy);
        if let Some(ability) = transitions {
            builder = builder.program_transitions(ability);
        }
        if let Some(record) = program.records().first() {
            return Err(Error::unsupported(
                record.name(),
                "records (keyed home rows and exclusive entity states) are not lowered yet",
            ));
        }
        let mut layouts = BTreeMap::new();
        let mut tables: BTreeMap<TableId, &'static str> = BTreeMap::new();
        for decl in program.entities() {
            if decl.scope() != RowScope::Branch {
                return Err(Error::unsupported(
                    decl.name(),
                    "only branch-scoped entities are lowered yet",
                ));
            }
            let (layout, aspects) = EntityLayout::lower(decl)?;
            builder = aspects
                .into_iter()
                .fold(builder.table(decl.table()), |b, a| b.aspect(a));
            if let Some(other) = tables.insert(decl.table(), decl.name()) {
                return Err(Error::Declaration(Box::new(
                    worth_query_decl::Error::TableCollision {
                        first: other.to_owned(),
                        second: decl.name().to_owned(),
                    },
                )));
            }
            layouts.insert(decl.name(), layout);
        }
        for decl in program.entities() {
            let parent = decl
                .owner()
                .and_then(|owner| program.entity(owner.parent()))
                .map(|p| p.table());
            builder = layouts[decl.name()].constrain(decl, builder, parent);
        }
        let mut relations = BTreeMap::new();
        for decl in program.relations() {
            let lowered = lower_relation(program, decl)?;
            relations.insert(decl.name(), lowered.kind());
            builder = builder.relation(lowered);
        }
        let (mut builder, indexes) =
            index::lower_indexes(program.indexes(), &mut layouts, builder)?;
        let mut schemes = BTreeMap::new();
        for scheme in program.naming_schemes() {
            let id = name_id("scheme", scheme.name());
            let continuity = match scheme.continuity_rules().first() {
                Some(DeclContinuity::Boundary) => ContinuityRule::Boundary,
                Some(DeclContinuity::ProducerRole) => ContinuityRule::ProducerRole,
                _ => ContinuityRule::Anchor,
            };
            builder = builder.naming(NamingScheme::new(id).continuity(continuity));
            schemes.insert(scheme.name(), id);
        }
        let history = HistoryLayout {
            table: TableId::new(name_id("table", HISTORY_TABLE)),
            aspect: ids::aspect_id(HISTORY_TABLE, "record", 0),
        };
        if tables.contains_key(&history.table) {
            return Err(Error::unsupported(
                HISTORY_TABLE,
                "a program table collides with the reserved history table",
            ));
        }
        let record = [
            FieldPolicy::Sensitive,
            FieldPolicy::Open,
            FieldPolicy::Open,
            FieldPolicy::Open,
            FieldPolicy::Open,
        ];
        let builder = builder.table(history.table).aspect(AspectDecl::fields(
            history.aspect,
            history.table,
            &record,
        ));
        Ok(Self {
            schema: builder.build()?,
            layouts,
            relations,
            indexes,
            schemes,
            history,
        })
    }

    pub(crate) fn layout(&self, entity: &'static str) -> Result<&EntityLayout, Error> {
        self.layouts
            .get(entity)
            .ok_or(Error::Undeclared { name: entity })
    }

    pub(crate) fn layouts(&self) -> impl Iterator<Item = &EntityLayout> {
        self.layouts.values()
    }

    pub(crate) fn relation(&self, name: &'static str) -> Result<u32, Error> {
        self.relations
            .get(name)
            .copied()
            .ok_or(Error::Undeclared { name })
    }

    pub(crate) fn index(&self, name: &'static str) -> Result<LoweredIndex, Error> {
        self.indexes
            .get(name)
            .copied()
            .ok_or(Error::Undeclared { name })
    }

    /// The indexes declared over `entity`, in name order.
    pub(crate) fn indexes_on(
        &self,
        entity: &str,
    ) -> impl Iterator<Item = (&'static str, LoweredIndex)> + '_ {
        let entity = entity.to_owned();
        self.indexes
            .iter()
            .filter(move |(_, index)| index.entity == entity)
            .map(|(name, index)| (*name, *index))
    }

    pub(crate) fn scheme(&self, name: &'static str) -> Result<u32, Error> {
        self.schemes
            .get(name)
            .copied()
            .ok_or(Error::Undeclared { name })
    }
}

fn lower_relation(program: &ProgramDecl, decl: &DeclRelation) -> Result<RelationDecl, Error> {
    if !decl.field_decls().is_empty() {
        return Err(Error::unsupported(
            decl.name(),
            "relation payload rows are not lowered yet; model them as an entity",
        ));
    }
    let table = |name: &'static str| {
        program
            .entity(name)
            .map(|e| e.table())
            .ok_or(Error::Undeclared { name })
    };
    let mut lowered = RelationDecl::new(decl.kind().get(), table(decl.from())?, table(decl.to())?);
    if !decl.has(GraphLaw::NoSelfEdge) {
        lowered = lowered.allow_self_edges();
    }
    lowered = lowered.on_delete(match decl.on_delete() {
        DeclDelete::Block => DeleteRule::Block,
        DeclDelete::Cascade => DeleteRule::Cascade,
    });
    for law in decl.graph_laws() {
        lowered = match *law {
            GraphLaw::Cardinality { max_out, max_in } => {
                lowered.cardinality(max_out.map(u64::from), max_in.map(u64::from))
            }
            GraphLaw::Acyclic => lowered.acyclic(),
            GraphLaw::CrossContext => lowered.allow_cross_context(),
            GraphLaw::Symmetric => lowered.symmetric(),
            GraphLaw::SamePartition => lowered.same_partition(),
            GraphLaw::Orbit => lowered.orbit_limit(u64::MAX),
            GraphLaw::MinReachability(_) => {
                return Err(Error::unsupported(
                    decl.name(),
                    "minimum reachability needs a root table the declaration does not name",
                ))
            }
            GraphLaw::NoSelfEdge | GraphLaw::UniqueEdge | GraphLaw::OnDelete(_) => lowered,
        };
    }
    Ok(lowered)
}

impl Lowered {
    /// The aspect and position holding declared field `field` of `entity`:
    /// its counter aspect for a counter, else its row-aspect slot.
    pub(crate) fn field_cell(
        &self,
        entity: &'static str,
        field: usize,
    ) -> Result<(worth_id::SchemaAspectId, usize), Error> {
        let layout = self.layout(entity)?;
        Ok(match layout.side_of(field) {
            Some(aspect) => (aspect, 0),
            None => (layout.row, field),
        })
    }
}

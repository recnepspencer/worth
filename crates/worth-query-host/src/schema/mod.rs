//! Lowering: a checked [`ProgramDecl`] becomes one relational schema under
//! the program's governed authorization, plus the layouts the front door
//! reads and writes typed rows through.

mod entity;
mod ids;
mod index;
mod record;
mod spatial;

use std::collections::BTreeMap;

use worth_authz::{Ability, RebacPolicy};
use worth_id::TableId;
use worth_query_decl::{
    DeleteRule as DeclDelete, GraphLaw, LineagePosture, NamedKind, NamingSchemeDecl, ProgramDecl,
    RelationDecl as DeclRelation, RowScope,
};
use worth_relational::{DeleteRule, NamingScheme, RelationDecl, Schema};

pub(crate) use entity::EntityLayout;
pub(crate) use ids::{digest_u32_after_u64, digest_u64, empty_slot, holds, name_id};
pub(crate) use index::{IndexPlan, LoweredIndex};
pub(crate) use record::{AspectLayout, HomeLayout};
pub(crate) use spatial::{bounds, grid, overlaps};

use crate::Error;

/// A program lowered onto the relational spine.
pub(crate) struct Lowered {
    pub(crate) schema: Schema,
    layouts: BTreeMap<&'static str, EntityLayout>,
    aspects: BTreeMap<&'static str, AspectLayout>,
    homes: BTreeMap<&'static str, HomeLayout>,
    relations: BTreeMap<&'static str, u32>,
    indexes: BTreeMap<&'static str, LoweredIndex>,
    schemes: BTreeMap<&'static str, u32>,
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
        let mut layouts = BTreeMap::new();
        let mut homes = BTreeMap::new();
        let mut tables: BTreeMap<TableId, &'static str> = BTreeMap::new();
        for decl in program.entities() {
            if decl.scope() != RowScope::Branch {
                homes.insert(decl.name(), HomeLayout::entity(decl)?);
                continue;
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
        for decl in program
            .entities()
            .iter()
            .filter(|d| d.scope() == RowScope::Branch)
        {
            let parent = decl
                .owner()
                .and_then(|owner| program.entity(owner.parent()))
                .map(|p| p.table());
            // Every branch entity was laid out above.
            let layout =
                (layouts.get(decl.name())).ok_or(Error::Undeclared { name: decl.name() })?;
            builder = layout.constrain(decl, builder, parent);
        }
        let (mut builder, records) = record::lower_records(program, &layouts, builder)?;
        homes.extend(records.homes);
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
            builder = builder.naming(lower_scheme(scheme, id)?);
            schemes.insert(scheme.name(), id);
        }
        Ok(Self {
            schema: builder.build()?,
            layouts,
            aspects: records.aspects,
            homes,
            relations,
            indexes,
            schemes,
        })
    }

    pub(crate) fn layout(&self, entity: &'static str) -> Result<&EntityLayout, Error> {
        self.layouts
            .get(entity)
            .ok_or(Error::Undeclared { name: entity })
    }

    pub(crate) fn aspect(&self, record: &'static str) -> Result<&AspectLayout, Error> {
        (self.aspects.get(record)).ok_or(Error::Undeclared { name: record })
    }

    /// The layout of a keyed record or a home or volatile entity.
    pub(crate) fn home(&self, row: &'static str) -> Result<&HomeLayout, Error> {
        (self.homes.get(row)).ok_or(Error::Undeclared { name: row })
    }

    /// Whether `table` holds a home entity's rows, which a branch row's
    /// reference keeps alive.
    pub(crate) fn is_home_entity(&self, table: worth_id::TableId) -> bool {
        (self.homes.values())
            .any(|home| home.key.is_none() && home.scope == RowScope::Home && home.table == table)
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

/// A naming scheme the spine enforces as declared: one entity's rows (whose
/// names continue with the row, so assembly refuses continuity rules on
/// them) and the default lineage postures. Relation and group schemes,
/// split discriminators and other postures are refused rather than
/// silently weakened.
fn lower_scheme(scheme: &NamingSchemeDecl, id: u32) -> Result<NamingScheme, Error> {
    let refuse = |why| Err(Error::unsupported(scheme.name(), why));
    if !matches!(scheme.kind(), NamedKind::Entity(_)) {
        return refuse(
            "only entity naming schemes are lowered yet; relation and group names are not",
        );
    }
    if !scheme.split_rules().is_empty() {
        return refuse("split discriminators are not lowered yet; drop `split(..)`");
    }
    if scheme.split_posture() != LineagePosture::default()
        || scheme.merge_posture() != LineagePosture::default()
    {
        return refuse("lineage postures other than mint_new are not lowered yet");
    }
    Ok(NamingScheme::new(id))
}

fn lower_relation(program: &ProgramDecl, decl: &DeclRelation) -> Result<RelationDecl, Error> {
    if !decl.field_decls().is_empty() {
        return Err(Error::unsupported(
            decl.name(),
            "relation payload rows are not lowered yet; model them as an entity",
        ));
    }
    let table = |name: &'static str| match program.entity(name) {
        Some(entity) if entity.scope() == RowScope::Branch => Ok(entity.table()),
        Some(_) => Err(Error::unsupported(
            decl.name(),
            "a relation joins branch entities; reference a home row by an entity field",
        )),
        None => Err(Error::Undeclared { name }),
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
        lowered =
            match *law {
                GraphLaw::Cardinality { max_out, max_in } => {
                    lowered.cardinality(max_out.map(u64::from), max_in.map(u64::from))
                }
                GraphLaw::Acyclic => lowered.acyclic(),
                GraphLaw::CrossContext => lowered.allow_cross_context(),
                GraphLaw::Symmetric => lowered.symmetric(),
                GraphLaw::SamePartition => lowered.same_partition(),
                GraphLaw::Orbit => return Err(Error::unsupported(
                    decl.name(),
                    "orbit laws are not enforced yet; drop `orbit` or model the group as an entity",
                )),
                GraphLaw::MinReachability(minimum) => lowered.min_in_degree(u64::from(minimum)),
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

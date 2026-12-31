//! Lowering: a checked [`ProgramDecl`] becomes one relational schema under
//! the program's governed authorization, plus the layouts the front door
//! reads and writes typed rows through.

mod cells;
mod class;
mod coverage;
mod entity;
mod follows;
mod formula;
mod ids;
mod index;
pub(crate) mod reduction;
pub use coverage::UndecidedReason;
mod work_stats;
pub(crate) use coverage::{gap_id, status_id, End, Settling};
pub(crate) use work_stats::WorkMeter;
pub use work_stats::{PairStats, PathStats};
mod lookups;
mod naming;
pub(crate) use naming::lower_scheme;
mod policy;
mod predicate;
pub(crate) use predicate::Predicate;
mod projection;
pub(crate) use projection::ordered_value;
mod fold;
pub(crate) use fold::{fold_fields, installed_fold};
mod record;
mod relation;
use relation::lower_relation;
mod rule;
mod settlement;
mod spatial;
pub(crate) use settlement::Settlement;

use std::collections::BTreeMap;

use worth_authz::{Ability, RebacPolicy, RelationKind};
use worth_id::{SchemaAspectId, TableId};
use worth_query_decl::{
    NamingSchemeDecl, ProgramDecl, ProgramParts, QueryDecl, RelationDecl as DeclRelation, RowScope,
    WorthEntity, WorthNamingScheme,
};
use worth_relational::{AspectDecl, DerivedDecl, RelationDecl, Schema};

pub(crate) use cells::{AspectWrite, RowState};
pub(crate) use class::ClassSide;
pub(crate) use entity::{answer_aspect, EntityLayout, FieldSlot};
pub(crate) use formula::{check_written, evaluate, Written};
pub(crate) use ids::{aspect_id, digest_u32_after_u64, digest_u64, empty_slot, holds};
pub(crate) use index::{IndexPlan, LoweredIndex};
pub(crate) use record::{AspectLayout, HomeLayout};
pub(crate) use spatial::{bounds, grid, grown, Window};

use crate::Error;

/// One tier-one output: the aspect it settles into on `table`'s rows and
/// the derived declaration the spine settles it by.
pub(crate) struct ProducedOutput {
    pub(crate) group: Option<(std::any::TypeId, worth_relational::GroupInputs)>,
    pub(crate) meter: Option<std::sync::Arc<WorkMeter>>,
    pub(crate) producer: &'static str,
    pub(crate) table: TableId,
    pub(crate) aspect: AspectDecl,
    pub(crate) derived: DerivedDecl,
}

/// The tier-one outputs a program settles, given its entity layouts.
pub(crate) type Outputs<'o> = &'o dyn Fn(
    &BTreeMap<TableId, EntityLayout>,
    &BTreeMap<&'static str, LoweredIndex>,
) -> Result<Vec<ProducedOutput>, Error>;

/// A program lowered onto the relational spine.
pub(crate) struct Lowered {
    pub(crate) meters: BTreeMap<&'static str, std::sync::Arc<WorkMeter>>,
    pub(crate) settlement: std::sync::Arc<Settlement>,
    pub(crate) schema: Schema,
    layouts: BTreeMap<TableId, EntityLayout>,
    aspects: BTreeMap<&'static str, AspectLayout>,
    homes: BTreeMap<&'static str, HomeLayout>,
    relations: BTreeMap<&'static str, u32>,
    indexes: BTreeMap<&'static str, LoweredIndex>,
    schemes: Schemes,
    pub(crate) groups: BTreeMap<std::any::TypeId, TableId>,
    produced: BTreeMap<&'static str, (TableId, SchemaAspectId)>,
    settling: BTreeMap<TableId, Settling>,
}

impl Lowered {
    /// Lowers `program` under `policy`, the program's authorization with
    /// every declared conflict-of-interest rule (`ProgramDecl::governed`),
    /// with the tier-one `outputs` its registered producers settle and
    /// each host-bound rule decided by the closure `bound` holds for it.
    pub(crate) fn lower(
        program: &ProgramDecl,
        policy: RebacPolicy,
        settlement: std::sync::Arc<Settlement>,
        reductions: &reduction::Registry,
        (transitions, outputs, bound): (Option<Ability>, Outputs<'_>, &crate::rules::RuleRegistry),
    ) -> Result<Self, Error> {
        let inherited = policy.inheriting().to_vec();
        let policy = class::inheriting(program.parts().entities, policy);
        let mut builder = Schema::builder()
            .program_name(program.name())
            .policy(policy);
        if let Some(binding) = class::profile_binding(program.parts()) {
            builder = builder.profile_binding(binding);
        }
        if let Some(ability) = transitions {
            builder = builder.program_transitions(ability);
        }
        if let Some(principal) = program.principal() {
            builder = builder.principals(principal.table());
        }
        let ProgramParts {
            entities,
            settled,
            // Bound with their callbacks, below.
            path_producers: _,
            pair_producers: _,
            records,
            relations: _,
            topological_ranks,
            folds: _,
            reaches: _, // Checked at assembly, read through the program.
            naming,
            observed: _, // Volatile channels have no stored schema.
            effects: _,  // Sent, never stored in a schema.
            // Field indexes come with the entities and records, so the
            // index list is read through `ProgramDecl::indexes`.
            reductions: _,
            indexes: _,
            // Checked at open (queries), enforced per commit (actions) or
            // per read (producers); ability sets and branch rules are the
            // governed policy already in `policy`. Rules lower below.
            actions: _,
            queries: _,
            producers: _,
            rules,
            abilities: _,
            branches: _,
            policies,
        } = *program.parts();
        let mut layouts: BTreeMap<TableId, EntityLayout> = BTreeMap::new();
        let mut homes = BTreeMap::new();
        for decl in entities.iter().chain(settled.iter().map(|r| r.layout())) {
            if decl.scope() != RowScope::Branch {
                homes.insert(decl.name(), HomeLayout::entity(decl));
                continue;
            }
            let (layout, aspects) = EntityLayout::lower(program, decl)?;
            if decl.is_witnessed() {
                let subject = decl.answers().map(|_| layout.aspect_of(0)).transpose()?;
                builder = builder.authored_witnesses(decl.table(), subject);
            }
            builder = aspects
                .into_iter()
                .fold(builder.table(decl.table()), |b, a| b.aspect(a));
            if let Some((field, _)) = decl.deadline() {
                builder = builder.valid_until(decl.table(), layout.aspect_of(usize::from(field))?);
            }
            // Assembly gave every declared table its own id.
            if let Some((field, value)) = decl.frozen_when()? {
                builder = builder.frozen_when(
                    decl.table(),
                    layout.aspect_of(field)?,
                    value,
                    crate::kernel::member_guard,
                );
            }
            layouts.insert(decl.table(), layout);
        }
        let settling = coverage::settling(program.parts(), &layouts)?;
        for rows in settling.values() {
            builder = coverage::install(builder, rows, program.indexes(), &layouts)?;
        }
        builder = class::lower_classes(entities, &mut layouts, builder);
        builder = formula::lower_formulas(program, &mut layouts, builder)?;
        for decl in program.entities().filter(|d| d.scope() == RowScope::Branch) {
            let parent = decl.owner().map(|owner| owner.table());
            let layout = layouts
                .get(&decl.table())
                .ok_or(worth_relational::Error::UnknownTable(decl.table()))?;
            builder = layout.constrain(decl, builder, parent);
        }
        let (mut builder, rows) = record::lower_records((entities, records), &layouts, builder)?;
        homes.extend(rows.homes);
        let mut kinds = BTreeMap::new();
        for decl in program.relations() {
            let mut lowered = lower_relation(program, decl, &inherited)?;
            if let Some(layout) = layouts.get(&lowered.from())
                && let Some((i, field)) = layout
                    .fields
                    .iter()
                    .enumerate()
                    .find(|(_, f)| f.linked_relation() == Some(decl.name()))
            {
                lowered = lowered.linked_by(layout.aspect_of(i)?, field.shape().is_optional());
            }
            kinds.insert(decl.name(), lowered.kind());
            builder = builder.relation(lowered);
            if decl.is_identifiable() {
                let table = decl.table();
                let (layout, aspects) =
                    EntityLayout::edge_of(program, (decl.name(), table), decl.field_decls())?;
                builder = aspects
                    .into_iter()
                    .fold(builder.table(table), |b, a| b.aspect(a));
                layouts.insert(table, layout);
            }
        }
        for rule in topological_ranks {
            let field = rule.rank_field();
            let name = field.row();
            let table = program
                .entity(name)
                .ok_or(Error::Undeclared { name })?
                .table();
            let layout = layouts.get(&table).ok_or(Error::Undeclared { name })?;
            let edges: Vec<_> = rule.edges().iter().map(|r| r.kind().get()).collect();
            builder = builder.topological_rank(
                table,
                layout.aspect_of(field.index())?,
                rule.owner().kind().get(),
                &edges,
            );
        }
        let (mut builder, mut indexes) =
            index::lower_indexes(program.indexes(), &layouts, builder)?;
        builder = reductions.install(program, &layouts, &mut indexes, builder)?;
        // All checks share one immutable map of declared probes and relations.
        let lookups = std::cell::LazyCell::new(|| {
            std::sync::Arc::new(lookups::Lookups {
                indexes: indexes.clone(),
                kinds: kinds.clone(),
            })
        });
        for rule in rules {
            let rule = bound.decide(*rule)?;
            builder =
                builder.invariant(rule::lower_rule(rule, program, &layouts, lookups.clone())?);
        }
        for declared in policies {
            builder =
                builder.branch_policy(policy::lower_policy(declared, program, &layouts, &lookups)?);
        }
        let mut produced = BTreeMap::new();
        let mut meters = BTreeMap::new();
        let mut groups = BTreeMap::new();
        let mut writers = BTreeMap::new();
        for output in outputs(&layouts, &indexes)? {
            if let Some((subject, group)) = output.group {
                groups.insert(subject, output.table);
                match writers.entry(group.name) {
                    std::collections::btree_map::Entry::Vacant(slot) => {
                        builder = builder.managed_group(group.clone())?;
                        slot.insert(group);
                    }
                    std::collections::btree_map::Entry::Occupied(slot) if slot.get() != &group => {
                        return Err(Error::unsupported(
                            group.name,
                            "conflicting group definitions",
                        ))
                    }
                    std::collections::btree_map::Entry::Occupied(_) => {}
                }
            }
            if let Some(meter) = output.meter {
                meters.insert(output.producer, meter);
            }
            if matches!(output.derived.order(), worth_relational::Order::Index(_))
                && let Some(layout) = layouts.get(&output.table)
                && let Some(ClassSide::Child { via, .. }) = layout.class
            {
                builder = builder.partition_index(output.aspect.id(), layout.aspect_of(via)?);
            }
            produced.insert(output.producer, (output.table, output.aspect.id()));
            builder = builder.aspect(output.aspect).derived(output.derived);
        }
        let mut schemes = BTreeMap::new();
        for scheme in naming {
            let name = scheme.name();
            let lowered = lower_scheme(program, scheme)?;
            schemes.insert(name, (lowered.id(), *scheme));
            builder = builder.naming(lowered);
        }
        builder = naming::lower_standings(&layouts, &schemes, builder)?;
        let schema = builder.build().map_err(|error| {
            let name = |table| {
                entities
                    .iter()
                    .find(|e| e.table() == table)
                    .map(|e| e.name())
            };
            if let worth_relational::Error::EmissionOwner {
                output,
                table,
                root,
                required,
            } = error
                && let Some((&producer, _)) =
                    produced.iter().find(|(_, (_, aspect))| *aspect == output)
                && let (Some(table), Some(root), Some(required)) =
                    (name(table), name(root), name(required))
            {
                return Error::EmissionOwner(Box::new(crate::EmissionOwner {
                    producer,
                    table,
                    root,
                    required,
                }));
            }
            if let worth_relational::Error::MissingRankedFootprint { output, root } = error
                && let Some((&producer, _)) =
                    produced.iter().find(|(_, (_, aspect))| *aspect == output)
                && let Some(entity) = entities.iter().find(|e| e.table() == root)
            {
                return Error::Schema {
                    producer,
                    root: entity.name(),
                };
            }
            Error::from(error)
        })?;
        for layout in layouts.values_mut() {
            if schema.disclosure_owner_table(layout.table) {
                layout.class = Some(ClassSide::Owner);
            }
        }
        for (&name, index) in &mut indexes {
            if let IndexPlan::Reduction { slot, aspect, .. } = &mut index.plan {
                let mut slots = schema
                    .indexes()
                    .iter()
                    .enumerate()
                    .filter(|(_, decl)| decl.aspect() == *aspect);
                let (Some((position, worth_relational::IndexDecl::Reduction { .. })), None) =
                    (slots.next(), slots.next())
                else {
                    return Err(Error::unsupported(name, "a group needs one physical index"));
                };
                *slot = position;
            }
        }
        Ok(Self {
            schema,
            settlement,
            layouts,
            aspects: rows.aspects,
            homes,
            relations: kinds,
            indexes,
            schemes,
            produced,
            groups,
            meters,
            settling,
        })
    }

    /// The table and aspect producer `name`'s tier-one output settles in.
    pub(crate) fn produced(&self, name: &'static str) -> Result<(TableId, SchemaAspectId), Error> {
        self.produced
            .get(name)
            .copied()
            .ok_or(Error::ProducerUnregistered { producer: name })
    }

    /// The program's declaration of the query named `name`, with the
    /// layout of the entity it reads.
    pub(crate) fn registered_query<'p>(
        &'p self,
        program: &'p ProgramDecl,
        name: &'static str,
    ) -> Result<(&'p QueryDecl, &'p EntityLayout), Error> {
        let query = (program.parts().queries.iter()).find(|query| query.name() == name);
        let query = query.ok_or(Error::Undeclared { name })?;
        let from = program.entity(query.from());
        let from = from.ok_or(Error::Undeclared { name: query.from() })?;
        Ok((query, self.layout(from.table())?))
    }

    /// The layout of the branch entity whose rows live in `table`.
    pub(crate) fn layout(&self, table: TableId) -> Result<&EntityLayout, Error> {
        let layout = self.layouts.get(&table);
        Ok(layout.ok_or(worth_relational::Error::UnknownTable(table))?)
    }

    /// The producer of the settled rows in `table`, if they are.
    pub(crate) fn settling(&self, table: TableId) -> Option<&Settling> {
        self.settling.get(&table)
    }

    pub(crate) fn aspect(&self, record: &'static str) -> Result<&AspectLayout, Error> {
        (self.aspects.get(record)).ok_or(Error::Undeclared { name: record })
    }

    /// The layout of a keyed record or a home entity.
    pub(crate) fn home(&self, row: &'static str) -> Result<&HomeLayout, Error> {
        (self.homes.get(row)).ok_or(Error::Undeclared { name: row })
    }

    /// Whether `table` holds a home entity's rows, which a branch row's
    /// reference keeps alive.
    pub(crate) fn is_home_entity(&self, table: worth_id::TableId) -> bool {
        (self.homes.values())
            .any(|home| home.key.is_none() && home.scope == RowScope::Home && home.table == table)
    }

    pub(crate) fn declared_relation_name(&self, kind: u32) -> Option<&'static str> {
        self.relations
            .iter()
            .find(|(_, k)| **k == kind)
            .map(|(name, _)| *name)
    }

    /// The declared relation of kind `kind`, or for an owner edge the
    /// owned entity.
    pub(crate) fn relation_name(&self, kind: u32) -> Option<&'static str> {
        self.declared_relation_name(kind).or_else(|| {
            (self.layouts.values())
                .find(|layout| layout.owner.is_some_and(|owner| owner.relation == kind))
                .map(|layout| layout.name)
        })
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

    /// The indexes declared over the entity in `table`, in name order.
    pub(crate) fn indexes_on(
        &self,
        table: TableId,
    ) -> impl Iterator<Item = (&'static str, LoweredIndex)> + '_ {
        self.indexes
            .iter()
            .filter(move |(_, index)| index.table == table)
            .map(|(name, index)| (*name, *index))
    }

    pub(crate) fn scheme<E: WorthEntity>(&self, name: &'static str) -> Result<u32, Error> {
        self.schemes
            .get(name)
            .filter(|(_, decl)| decl.entity() == E::ENTITY.name())
            .map(|(id, _)| *id)
            .ok_or(Error::Undeclared { name })
    }

    pub(crate) fn pick_scheme(&self, field: &worth_query_decl::FieldDecl) -> Result<u32, Error> {
        field
            .name_scheme()
            .and_then(|s| self.schemes.get(s.name()))
            .map(|(id, _)| *id)
            .ok_or(Error::Undeclared { name: field.name() })
    }

    pub(crate) fn typed_scheme<S: WorthNamingScheme>(&self) -> Result<u32, Error>
    where
        S::Target: WorthEntity,
    {
        admit_scheme::<S>(&self.schemes)
    }
}

/// Each declared naming scheme's lowered id and declaration, by name.
pub(crate) type Schemes = BTreeMap<&'static str, (u32, NamingSchemeDecl)>;

/// The lowered id of `S`: a scheme the program declares exactly as `S`
/// states it, naming `S::Target`. Every typed use of a scheme admits it
/// here, so no witness names a scheme for an entity it does not name.
pub(crate) fn admit_scheme<S: WorthNamingScheme>(schemes: &Schemes) -> Result<u32, Error>
where
    S::Target: WorthEntity,
{
    let name = S::SCHEME.name();
    let target = <S::Target as WorthEntity>::ENTITY.name();
    (schemes.get(name))
        .filter(|(_, decl)| *decl == S::SCHEME && decl.entity() == target)
        .map(|(id, _)| *id)
        .ok_or(Error::Undeclared { name })
}

impl Lowered {
    /// The aspect and position holding declared field `field` of the entity
    /// in `table`: the field's own aspect, whose one field it is.
    pub(crate) fn field_cell(
        &self,
        table: TableId,
        field: usize,
    ) -> Result<(worth_id::SchemaAspectId, usize), Error> {
        Ok((self.layout(table)?.aspect_of(field)?, 0))
    }
}

/// Resolve the exact typed declaration, including on a program face.
pub(crate) fn reach<R: worth_query_decl::WorthReach>(
    installed: &[worth_query_decl::ReachDecl],
) -> Result<worth_relational::ReachPlan, Error> {
    let decl = R::REACH;
    if !crate::kernel::graph_admitted(installed.contains(&decl), decl.matches::<R>()) {
        return Err(Error::Undeclared { name: decl.name() });
    }
    Ok(worth_relational::ReachPlan::new(
        decl.name(),
        decl.over().table(),
        decl.along().iter().map(|r| r.kind().get()),
        decl.limits(),
    ))
}

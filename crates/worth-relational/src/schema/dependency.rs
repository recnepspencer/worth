//! Schema-level value dependencies. Identity references and opening-head
//! departures consume no value from the candidate.
use super::derived::FormulaInputs;
use super::{Catalog, DerivedDecl, EdgeDirection, LinkedTarget, Order};
use crate::Error;
use std::collections::BTreeSet;
use worth_id::{SchemaAspectId, TableId};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Observed {
    Aspect(SchemaAspectId),
    Edges {
        relation: u32,
        direction: EdgeDirection,
    },
    Index(SchemaAspectId),
    Names(TableId),
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Reach {
    Settled,
    EarlierRanks,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OrderProblem {
    Cycle,
    LateInput,
    WrongRoot,
    MissingSupplier,
    DepthOverflow,
}

/// One edge in reader-to-supplier order.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct DependencyStep {
    pub reader: SchemaAspectId,
    pub writer: SchemaAspectId,
    pub observed: Observed,
    pub reach: Reach,
}

impl DependencyStep {
    pub(super) fn refusal(self, problem: OrderProblem) -> Error {
        Error::ProducerOrder {
            problem,
            path: Box::new([self]),
        }
    }
}

impl DerivedDecl {
    #[must_use]
    pub fn observes(mut self, input: Observed, reach: Reach) -> Self {
        self.observations.insert((input, reach));
        if matches!(input, Observed::Index(_)) {
            self.indexed = 2;
        }
        self
    }

    pub(crate) fn strict(&self, input: Observed) -> bool {
        self.observations.contains(&(input, Reach::EarlierRanks))
            && !self.observations.contains(&(input, Reach::Settled))
    }

    pub fn observations(&self) -> impl ExactSizeIterator<Item = (Observed, Reach)> + '_ {
        self.observations.iter().copied()
    }

    #[must_use]
    pub fn ranked(mut self, field: SchemaAspectId, owner: SchemaAspectId) -> Self {
        self.order = Order::Ranked { field, owner };
        self
    }

    /// The input is the previous ownership set, never this writer's current rows.
    #[must_use]
    pub fn reads_departing(mut self) -> Self {
        self.departing = true;
        self
    }
    pub fn observes_departures(&self) -> bool {
        self.departing
    }

    /// A declared expression names its exact operands.
    #[must_use]
    pub fn formula(mut self, inputs: impl IntoIterator<Item = SchemaAspectId>) -> Self {
        self.formula = Some(FormulaInputs::Fixed);
        self.observations.extend(
            inputs
                .into_iter()
                .map(|id| (Observed::Aspect(id), Reach::Settled)),
        );
        self
    }
    /// The envelope schedules possible operands. The signal graph tracks
    /// the actual reads of the expression written on each candidate row.
    #[must_use]
    pub fn editable_formula(self, envelope: impl IntoIterator<Item = SchemaAspectId>) -> Self {
        let mut declaration = self.formula(envelope);
        declaration.formula = Some(FormulaInputs::Editable);
        declaration
    }

    pub fn is_formula(&self) -> bool {
        self.formula.is_some()
    }

    pub(super) fn structural_inputs(&self, c: &Catalog) -> BTreeSet<(Observed, Reach)> {
        let mut inputs = self.observations.clone();
        let mut add = |input| {
            inputs.insert((input, Reach::Settled));
        };
        if let Order::Ranked { field, .. } = self.order {
            // Earlier-rank enumeration sees the authored population, including
            // empty prefixes. Its posting must exist before the first callback.
            let subject = c.aspects.get(&self.output).map(|a| a.table());
            for order in c.derived.iter().filter(|d| d.rank_input() == Some(field)) {
                let table = c.aspects.get(&order.output).map(|a| a.table());
                if table == subject || table == c.aspects.get(&field).map(|a| a.table()) {
                    add(Observed::Aspect(order.output));
                }
            }
        }
        if let Some((source, _)) = self.footprint_binding() {
            add(Observed::Aspect(source));
        }
        let edge = |relation, direction| Observed::Edges {
            relation,
            direction,
        };
        for link in &self.linked_inputs {
            add(edge(link.relation, EdgeDirection::Out));
            if let Some(rel) = c.relations.get(&link.relation) {
                add(Observed::Names(rel.to()));
            }
            match link.target {
                LinkedTarget::Direct => {}
                LinkedTarget::Back(kind) => add(edge(kind, EdgeDirection::In)),
                LinkedTarget::KeyedChild => {
                    if let Some(a) = c.aspects.get(&link.field)
                        && let Some(class) = c.classes.child(a.table())
                    {
                        add(edge(class.via, EdgeDirection::In));
                    }
                }
            }
            add(Observed::Aspect(link.field));
        }
        if let Some(path) = self.path_inputs() {
            add(Observed::Aspect(path.start));
            add(Observed::Index(path.members));
            add(edge(path.inward, EdgeDirection::Out));
            for &field in &path.fields {
                add(Observed::Aspect(field));
            }
        }
        if let Some(pair) = self.pair_inputs() {
            for end in &pair.ends {
                add(Observed::Index(end.index));
                for &field in end.keys.iter().chain(&end.status) {
                    add(Observed::Aspect(field));
                }
            }
            for &field in pair.fields.iter().chain(&pair.detail) {
                add(Observed::Aspect(field));
            }
        }
        inputs
    }

    pub(super) fn dependencies(&self, c: &Catalog) -> Result<BTreeSet<DependencyStep>, Error> {
        let reader = self.output;
        let mut edges = BTreeSet::new();
        let subject = c
            .aspects
            .get(&reader)
            .ok_or(Error::UnknownAspect(reader))?
            .table();
        if let Some(&writer) = c.emitted.get(&subject) {
            edges.insert(DependencyStep {
                reader,
                writer,
                observed: Observed::Names(subject),
                reach: Reach::Settled,
            });
        }
        for (observed, reach) in self.observations() {
            let step = |writer| DependencyStep {
                reader,
                writer,
                observed,
                reach,
            };
            let missing = |id| step(id).refusal(OrderProblem::MissingSupplier);
            let mut add = |id| {
                edges.insert(step(id));
            };
            match observed {
                Observed::Aspect(id) | Observed::Index(id) => {
                    let a = c.aspects.get(&id).ok_or_else(|| missing(id))?;
                    if let Some(&writer) = c.emitted.get(&a.table()) {
                        add(writer);
                    }
                    if c.derived_by_output.contains_key(&id) {
                        add(id);
                    }
                    if matches!(observed, Observed::Index(_)) {
                        if !c.indexes.iter().any(|index| index.aspect() == id) {
                            return Err(missing(id));
                        }
                        for &source in a.index_sources() {
                            if !c.aspects.contains_key(&source) {
                                return Err(missing(source));
                            }
                            if c.derived_by_output.contains_key(&source) {
                                add(source);
                            }
                        }
                    }
                }
                Observed::Names(table) => {
                    if !c.tables.contains(&table) {
                        return Err(missing(reader));
                    }
                    if let Some(&writer) = c.emitted.get(&table) {
                        add(writer);
                    }
                }
                Observed::Edges { relation, .. } => {
                    if !c.relations.contains_key(&relation) {
                        return Err(missing(reader));
                    }
                    if let Some(&writer) = c.emitted_links.get(&relation) {
                        add(writer);
                    }
                }
            }
        }
        Ok(edges)
    }
}

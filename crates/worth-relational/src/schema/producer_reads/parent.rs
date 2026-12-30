//! Reads of the opening head fence publication but never subscribe a
//! producer to its own writes. Workers read independent drafts and return
//! only their observations to the committing transaction.
use super::{DerivedReads, Local, PlannedName, ProducerStop, Unproduced};
use crate::rows::{ownership, Draft, ReadCheck, ReadSet, RowKey, RowSpace};
use crate::schema::ProducerDefect;
use crate::schema::{DerivedDecl, DerivedOutput};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};
use worth_id::{EntityId, SchemaAspectId, ScopeKey, TableId};
use worth_signal::NodeId;

/// The opening head as one run of one producer reads it.
pub(crate) struct Parent<'a> {
    pub(super) shared: &'a super::Shared<'a>,
    rows: RefCell<Draft>,
    incoming: Option<&'a Incoming>,
    /// The run was shown what a landing leaves standing.
    landing: Cell<bool>,
}

/// The opening head as the producers of one wave read it.
pub(crate) struct Parents<'a> {
    pub(crate) shared: &'a super::Shared<'a>,
    base: &'a RowSpace,
    incoming: Option<&'a Incoming>,
    seen: Mutex<BTreeMap<NodeId, Opened>>,
}

/// What a producer's last run, or the earlier answer it took over, read
/// outside the graph.
pub(crate) struct Opened {
    pub(crate) reads: ReadSet,
    /// `reads` is all of it. A run shown what a landing leaves standing
    /// rests on that landing too, which no read set names.
    pub(crate) whole: bool,
}

/// The slots a landing leaves standing, for each writer whose rows only
/// the source moved on. The commit that lands them decides these once.
pub(crate) struct Incoming {
    pub(crate) source: RowSpace,
    pub(crate) sets: BTreeMap<RowKey, Standing>,
    /// The row here that each source row lands on, where they differ.
    pub(crate) ids: BTreeMap<EntityId, EntityId>,
}

pub(crate) struct Standing {
    /// The disclosure owner, as the source knows it.
    pub(crate) owner: EntityId,
    pub(crate) slots: BTreeMap<Local, Holder>,
}

#[derive(Clone, Copy)]
pub(crate) enum Holder {
    Target(EntityId),
    /// A source row, and whether its name descends from another.
    Source {
        id: EntityId,
        descends: bool,
    },
}

impl Standing {
    /// Whether settlement can land `emitted` on this image. The
    /// target cannot consume a row only the source held, nor land one
    /// member of a lineage without the rest.
    fn admits(&self, emitted: &super::emission::Building) -> bool {
        let taken = |local: &Local, plan: &PlannedName| {
            let mut parents = plan.parents(local.0).into_iter().filter(|key| key != local);
            parents.any(|key| matches!(self.slots.get(&key), Some(Holder::Source { .. })))
        };
        let descended = |holder: &Holder| matches!(holder, Holder::Source { descends: true, .. });
        !emitted.names.iter().any(|(local, plan)| taken(local, plan))
            && (self.slots.iter().filter(|(_, holder)| descended(holder)))
                .all(|(local, _)| emitted.rows.contains_key(local))
    }
}

impl<B> PlannedName<B> {
    /// The slots of `table` this name comes from.
    pub(crate) fn parents(&self, table: u32) -> Vec<Local> {
        match self {
            Self::Birth(..) | Self::Retire => Vec::new(),
            Self::Split(key, _) => vec![(table, key.clone())],
            Self::Merge(keys) => keys.iter().map(|key| (table, key.clone())).collect(),
            Self::MergeKeeping(keeper, absorbed) => std::iter::once(keeper)
                .chain(absorbed)
                .map(|key| (table, key.clone()))
                .collect(),
        }
    }
}

impl<'a> Parents<'a> {
    pub(crate) fn new(
        base: &'a RowSpace,
        incoming: Option<&'a Incoming>,
        shared: &'a super::Shared<'a>,
    ) -> Self {
        Self {
            shared,
            base,
            incoming,
            seen: Mutex::default(),
        }
    }

    pub(crate) fn run<T>(&self, node: NodeId, run: impl FnOnce(&Parent<'_>) -> T) -> T {
        let parent = Parent {
            shared: self.shared,
            rows: RefCell::new(Draft::new(self.base.clone())),
            incoming: self.incoming,
            landing: Cell::default(),
        };
        let result = run(&parent);
        let opened = Opened {
            reads: parent.rows.into_inner().into_reads(),
            whole: !parent.landing.get(),
        };
        self.saw(node, opened);
        result
    }

    /// Whether an answer of `writer` that rests on `reads` of its opening
    /// head, and on nothing else outside the graph, stands on this one.
    /// Whatever cannot be read here is not known to stand.
    pub(crate) fn proves(&self, writer: &RowKey, reads: &ReadSet) -> bool {
        let landing = |incoming: &Incoming| incoming.sets.contains_key(writer);
        !self.incoming.is_some_and(landing)
            && reads.checks(self.base).all(|check| match check {
                Ok(ReadCheck::Point { seen, now }) => seen == now,
                Ok(ReadCheck::Range { seen, now }) => seen == now,
                Err(_) => false,
            })
    }

    pub(crate) fn saw(&self, node: NodeId, opened: Opened) {
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        seen.insert(node, opened);
    }

    pub(crate) fn into_seen(self) -> BTreeMap<NodeId, Opened> {
        self.seen
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Terminal {
    pub(crate) subject: EntityId,
    pub(crate) output: SchemaAspectId,
    pub(crate) owner: EntityId,
    pub(crate) scope: ScopeKey,
    pub(crate) via: u32,
}

/// Which prior slots an evaluation reads.
#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub(super) enum Image {
    #[default]
    Unread,
    /// What a landing leaves standing.
    Standing,
    /// The opening head alone.
    Opening,
}

impl<'r> DerivedReads<'r, '_> {
    /// Merged inputs may ask for less than the source had already made.
    /// The target's own slots then decide, as they would for an edit. Only
    /// what a callback may refuse or emit is judged again. An interruption, a
    /// withheld input and an illegal order stand.
    pub(super) fn produce(
        &mut self,
        decl: &DerivedDecl,
        child: Option<(&[u8], &[u8])>,
    ) -> Result<DerivedOutput, Unproduced> {
        let result = self.run(decl, child);
        if self.image != Image::Standing || !self.latches.revisable() {
            return result;
        }
        let refused = result.is_err() || self.emission_failed || self.latches.is_refused();
        let landed = self.incoming().map(|(_, set)| set.admits(&self.emitted));
        if !refused && landed != Some(false) {
            return result;
        }
        self.image = Image::Opening;
        self.emitted = Default::default();
        self.emission_failed = false;
        self.latches = Default::default();
        self.run(decl, child)
    }

    fn incoming(&self) -> Option<(&'r Incoming, &'r Standing)> {
        let incoming = self.parent?.incoming?;
        let set = incoming.sets.get(&ownership(self.subject, self.output))?;
        Some((incoming, set))
    }

    pub(crate) fn with_parent<T>(
        &mut self,
        table: TableId,
        fields: &[SchemaAspectId],
        read: impl FnOnce(
            &mut Draft,
            Terminal,
            Option<(&Incoming, &Standing)>,
        ) -> Result<T, crate::Error>,
    ) -> Result<T, ProducerStop> {
        let Some(parent) = self.parent.filter(|_| {
            self.schema
                .producer(self.output)
                .is_some_and(|(_, d)| d.observes_departures())
                && self.schema.emitter(table) == Some(self.output)
                && !self.schema.witnessed(table)
        }) else {
            return Err(self.defect(ProducerDefect::Undeclared));
        };
        for &field in fields {
            self.admit_fields(field)?;
            if self.schema.produces(field)
                || !self.schema.aspect(field).is_ok_and(|a| a.table() == table)
            {
                return Err(self.defect(ProducerDefect::Undeclared));
            }
        }
        let at = self
            .placement(self.subject)?
            .ok_or_else(|| self.defect(ProducerDefect::MissingRow))?;
        let via = self
            .schema
            .classes()
            .child(table)
            .ok_or_else(|| self.defect(ProducerDefect::Undeclared))?
            .via;
        let writer = Terminal {
            via,
            subject: self.subject,
            output: self.output,
            owner: self.subject_scope()?,
            scope: at.scope,
        };
        let incoming = self.incoming().filter(|_| self.image != Image::Opening);
        if incoming.is_some() {
            self.image = Image::Standing;
            parent.landing.set(true);
        }
        let result = read(&mut parent.rows.borrow_mut(), writer, incoming);
        result.map_err(|e| self.unread(e))
    }
}

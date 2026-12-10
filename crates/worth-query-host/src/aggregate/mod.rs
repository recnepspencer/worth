//! Live aggregates: a reduction of one integer field over the rows of an
//! entity a principal may observe, kept current incrementally. A refresh
//! reads only the rows the branch changed since the last one, as the
//! principal's view discloses them, and re-reduces one path of a
//! [`ReductionTree`] per changed row, `O(log N)`; a change of the
//! principal's authority rebuilds it, so a revoked row or field leaves the
//! answer at once; under a policy that inherits or withholds through
//! relation edges, every commit does. A row whose field is withheld contributes nothing.

mod reduce;

use std::marker::PhantomData;
use std::sync::Arc;

use worth_authz::DisclosedField;
use worth_exec::{CancellationSource, ExecutionBudget, ReductionTree, Work};
use worth_id::{BranchId, CommitId, EntityId};
use worth_query_decl::{Declares, FieldRef, WorthEntity};
use worth_relational::{ReadView, Select};
use worth_value::Value;

pub use reduce::Aggregate;
use reduce::{Partial, Row};

use crate::disclose::{disclose_row, slots_of, Slots};
use crate::home::{Core, DisclosureFingerprint};
use crate::lifecycle::FrontDoorOp;
use crate::schema::EntityLayout;
use crate::session::{changes_between, Session};
use crate::Error;

/// How many changed rows a refresh applies one by one before rebuilding.
const REBUILD_PAST: usize = 4096;

/// One integer field of `E`, reduced over the rows the session's principal
/// observes on its branch.
pub struct LiveAggregate<P, E> {
    core: Arc<Core>,
    principal: EntityId,
    branch: BranchId,
    field: usize,
    tree: ReductionTree<Row, i64, Partial>,
    at: Option<(CommitId, DisclosureFingerprint)>,
    work: u64,
    of: PhantomData<fn() -> (P, E)>,
}

impl<P> Session<P> {
    /// A live reduction of `field` over the rows of `E` the principal
    /// observes on the session's branch now; [`LiveAggregate::refresh`]
    /// brings it to the branch head.
    pub fn aggregate<E: WorthEntity>(
        &self,
        field: FieldRef<E, i64>,
    ) -> Result<LiveAggregate<P, E>, Error>
    where
        P: Declares<E>,
    {
        self.core.admit(FrontDoorOp::Aggregate)?;
        let mut live = LiveAggregate {
            core: self.core.clone(),
            principal: self.principal(),
            branch: self.branch()?,
            field: field.index(),
            tree: ReductionTree::new(),
            at: None,
            work: 0,
            of: PhantomData,
        };
        live.refresh()?;
        Ok(live)
    }
}

impl<P, E: WorthEntity> LiveAggregate<P, E> {
    /// The reduction as of the branch head now. The posture is read before
    /// the view, so a change between the two moves the next refresh rather
    /// than never; it is bound to the head when the policy reads relation
    /// edges, which row changes never name, so such a move rebuilds.
    pub fn refresh(&mut self) -> Result<Aggregate, Error> {
        let core = self.core.clone();
        core.admit(FrontDoorOp::Aggregate)?;
        let posture = core.posture(self.principal, self.branch)?;
        let view = core.rel.view(self.branch, self.principal, None)?;
        let posture = core.bound_to(posture, view.commit());
        let layout = core.lowered.layout(E::ENTITY.table())?;
        let work = Work::new(
            core.config.workers,
            ExecutionBudget::new(None, None),
            CancellationSource::new().token(),
        );
        let head = view.commit();
        match self.at {
            Some((at, seen)) if seen == posture && at == head => {}
            Some((at, seen)) if seen == posture => match self.changes(&view, at)? {
                Some(changed) => self.apply(&work, &view, layout, &changed)?,
                None => self.rebuild(&work, &view, layout)?,
            },
            _ => self.rebuild(&work, &view, layout)?,
        }
        self.at = Some((head, posture));
        self.work = work.ledger().work_units();
        Ok(self.value())
    }

    /// The reduction as of the last refresh.
    pub fn value(&self) -> Aggregate {
        Partial::answer(self.tree.value())
    }

    /// How many rows the reduction holds.
    pub fn len(&self) -> usize {
        self.tree.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tree.is_empty()
    }

    /// The work units the last refresh spent: one per tree node it
    /// re-reduced, so a refresh over `k` changed rows of `N` spends
    /// `O(k log N)`.
    pub fn last_refresh_work(&self) -> u64 {
        self.work
    }

    /// The rows of `E` changed since `at`; `None` when too many changed or
    /// `at` left the branch's history, so the reduction is rebuilt.
    fn changes(&self, view: &ReadView, at: CommitId) -> Result<Option<Vec<EntityId>>, Error> {
        let table = E::ENTITY.table();
        match changes_between(&self.core, view, at, REBUILD_PAST) {
            Ok(changes) => Ok(changes.map(|changes| {
                (changes.into_iter())
                    .map(|change| change.entity)
                    .filter(|entity| entity.table() == table)
                    .collect()
            })),
            Err(Error::Relational(error))
                if matches!(*error, worth_relational::Error::UnknownCommit(_)) =>
            {
                Ok(None)
            }
            Err(other) => Err(other),
        }
    }

    fn apply(
        &mut self,
        work: &Work,
        view: &ReadView,
        layout: &EntityLayout,
        changed: &[EntityId],
    ) -> Result<(), Error> {
        for entity in changed {
            let value = match disclose_row(view, layout, *entity)? {
                Some((_, slots)) => self.value_in(&slots),
                None => None,
            };
            match value {
                Some(value) => self.tree.insert(work, Row(*entity), value)?,
                None => self.tree.remove(work, &Row(*entity))?,
            };
        }
        Ok(())
    }

    fn rebuild(
        &mut self,
        work: &Work,
        view: &ReadView,
        layout: &EntityLayout,
    ) -> Result<(), Error> {
        let page = view.select(&Select::new(layout.row).page(usize::MAX - 1, None))?;
        let mut entries = Vec::new();
        for row in page.into_rows() {
            let slots = slots_of(view, layout, &row)?;
            if let Some(value) = self.value_in(&slots) {
                entries.push((Row(row.row().entity()), value));
            }
        }
        self.tree = ReductionTree::build(work, entries)?;
        Ok(())
    }

    /// The field's value in `slots`, when the reader observes it.
    fn value_in(&self, slots: &Slots) -> Option<i64> {
        match slots.get(self.field) {
            Some(Some(DisclosedField::Value(Value::Int(value)))) => Some(*value),
            _ => None,
        }
    }
}

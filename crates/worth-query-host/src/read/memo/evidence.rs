//! What an answer was computed or validated from: the disclosure it was
//! read under, the dependencies it carries and the views that release it.

use std::collections::BTreeSet;
use std::sync::Arc;

use worth_authz::Rights;
use worth_home::ReleaseFence;
use worth_id::CommitId;
use worth_query_decl::ProducerDecl;
use worth_relational::ReadView;

use super::Reading;
use crate::disclose::Pinned;
use crate::home::DisclosureFingerprint;
use crate::memo::{Cached, MemoField};
use crate::Error;

#[derive(Default)]
pub(super) struct Evidence {
    pub(super) dependencies: BTreeSet<MemoField>,
    pub(super) recording: crate::memo::Recording,
    pub(super) views: Vec<Arc<ReadView>>,
    pub(super) cached: Vec<Arc<ReadView>>,
    pub(super) incomplete: bool,
    pub(super) pending: super::publication::Pending,
}

impl Evidence {
    pub(super) fn observe(&mut self, pinned: &Pinned, field: MemoField) {
        if pinned.is_attempt() || self.incomplete || self.dependencies.contains(&field) {
            return;
        }
        let units = match &field {
            MemoField::Predicate(_, bytes) => (16 + bytes.len()).div_ceil(64),
            MemoField::Batch {
                sources,
                projected,
                targets,
                ..
            } => (24 + 16 * sources.len() + 4 * projected.len()).div_ceil(64) + targets.len(),
            MemoField::Reading { rows, .. } => rows.as_ref().map_or(1, Vec::len),
            MemoField::Output(..) | MemoField::Incident { .. } | MemoField::Witness { .. } => 1,
        };
        if self.recording.charge(&pinned.core.memo, units) {
            self.dependencies.insert(field);
        } else {
            self.incomplete = true;
        }
    }

    /// What a demand of `reading` leaves its parent: the child's evidence
    /// and the child's own reading.
    pub(super) fn demanded(mut self, decl: ProducerDecl, reading: &Reading<'_>) -> Self {
        self.incomplete |=
            decl.requires_fresh_occurrence() || (self.views.is_empty() && self.cached.is_empty());
        self.dependencies.insert(MemoField::Reading {
            producer: decl.name(),
            relation: reading.relation,
            rows: reading.named_rows(),
        });
        self
    }

    /// Dependencies are a sorted set, so their union never depends on the
    /// order demands are merged in.
    pub(super) fn merge(&mut self, demand: Self) {
        self.incomplete |= demand.incomplete;
        self.pending.merge(demand.pending);
        self.cached.extend(demand.cached);
        self.views.extend(demand.views);
        self.dependencies.extend(demand.dependencies);
    }

    /// Takes over `cached`, released through the view that
    /// [relies](MemoDisclosure::relying) on what it read.
    pub(super) fn hit(&mut self, cached: &Cached, view: Arc<ReadView>) {
        self.dependencies.clone_from(&cached.dependencies);
        // Only single-posture answers can be published. All their views
        // reduce to one exact fence at this pin, including after reopen.
        self.cached.push(view);
    }

    /// Keeps the views one computation read through, and the witnesses it
    /// relied on beside its answer. The head can hide a settled row from an
    /// older pin and show it again with no key moving, so where rows are
    /// settled only an answer computed at the head is anyone else's.
    pub(super) fn computed(&mut self, own: Vec<Arc<ReadView>>) {
        for view in &own {
            self.incomplete |= head_decides(view);
            let read = view.witnesses_read().into_iter();
            self.dependencies
                .extend(read.map(|(entity, scope, needed)| MemoField::Witness {
                    entity,
                    scope,
                    needed: needed.stored(),
                }));
        }
        self.views.extend(own);
    }

    pub(super) fn release(&self, pinned: &Pinned) -> Result<(), Error> {
        let observed: Vec<_> = self.views.iter().map(Arc::as_ref).collect();
        let cached: Vec<_> = self.cached.iter().map(Arc::as_ref).collect();
        let fence = ReleaseFence::Memo {
            observed: &observed,
            cached: &cached,
        };
        pinned.core.release_after(fence, None, || Ok(()))
    }
}

/// Whether a head other than the commit `view` reads decides which settled
/// rows it shows: it may show others under the next.
fn head_decides(view: &ReadView) -> bool {
    !view.at_head() && view.settles_rows()
}

/// The posture and view one reading is answered under.
#[derive(Clone)]
pub(super) struct MemoDisclosure {
    pub(super) posture: DisclosureFingerprint,
    pub(super) view: Arc<ReadView>,
}

impl MemoDisclosure {
    pub(super) fn capture(pinned: &Pinned) -> Result<Self, Error> {
        let (posture, view) = pinned.disclosed()?;
        Ok(Self { posture, view })
    }

    /// An answer found valid here may leave out a row that only the head
    /// hides, so it must not be stored as an answer at this commit.
    pub(super) fn fenced_by_another(&self) -> bool {
        head_decides(&self.view)
    }

    pub(super) fn same_view(&self, other: &Self) -> bool {
        self.posture == other.posture && Arc::ptr_eq(&self.view, &other.view)
    }

    /// The commit whose rows these are. A merge candidate carries the id of
    /// the target head it replaces, so here it is named apart: nothing
    /// published at that head was computed on these rows.
    pub(super) fn commit(&self) -> CommitId {
        if self.view.is_candidate() {
            CommitId::from_bytes([u8::MAX; 32])
        } else {
            self.view.commit()
        }
    }

    /// The view to release `cached` through: this disclosure's, relying on
    /// every witness the answer read. `None` once the reader may no longer
    /// read one, which an unchanged posture does not tell.
    pub(super) fn relying(
        &self,
        pinned: &Pinned,
        cached: &Cached,
    ) -> Result<Option<Arc<ReadView>>, Error> {
        let mut read = Vec::new();
        for dependency in &cached.dependencies {
            // Witnesses sort before the durable observation tail.
            if !matches!(dependency, MemoField::Witness { .. }) {
                break;
            }
            if let MemoField::Witness {
                entity,
                scope,
                needed: (builtin, domain),
            } = dependency
            {
                let needed = Rights::from_stored(*builtin, domain.iter().copied());
                let Some(needed) = needed else {
                    return Ok(None);
                };
                read.push((*entity, *scope, needed));
            }
        }
        if read.is_empty() {
            return Ok(Some(self.view.clone()));
        }
        // An attempt is one answer: its preview releases the shared view.
        let view = match pinned.is_attempt() {
            true => self.view.clone(),
            false => self.view.for_answer(),
        };
        if !view.rely_on_witnesses(read)? {
            return Ok(None);
        }
        let released = pinned.is_attempt() || hands_over(pinned, &view)?;
        Ok(released.then_some(view))
    }

    /// Whether an answer under this disclosure may be handed over now. The
    /// preview releases an attempt's answers itself, once, at its end.
    pub(super) fn current(&self, pinned: &Pinned) -> Result<bool, Error> {
        if pinned.is_attempt() {
            return Ok(self.same_view(&Self::capture(pinned)?));
        }
        Ok(hands_over(pinned, &self.view)? && self.same_view(&Self::capture(pinned)?))
    }
}

/// Whether what a memo answers through `view` may be handed over now.
fn hands_over(pinned: &Pinned, view: &ReadView) -> Result<bool, Error> {
    let fence = ReleaseFence::Memo {
        observed: &[],
        cached: &[view],
    };
    match pinned.core.release_after(fence, None, || Ok(())) {
        Ok(()) => Ok(true),
        Err(Error::ReleaseUnavailable) => Ok(false),
        Err(failed) => Err(failed),
    }
}

//! Fields never merged automatically. A change the source of a merge brings
//! to a manual field's aspect — one-sided or not — escalates it to an
//! explicit resolution, unless the field's predicate, given the base,
//! target ("ours") and source ("theirs") values, lets it merge by its
//! ordinary law. A predicate is decided only over an open field: a value
//! disclosure may withhold from the merger is never evaluated, and
//! escalates. A manual field is one single-field aspect, so the rule
//! names no position.

use std::fmt;
use std::sync::Arc;

use worth_authz::AbilityId;
use worth_value::Value;

/// One manual field's three values in a merge; `None` where the field is
/// absent or cleared on that side.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug)]
pub struct ManualSides<'a> {
    pub base: Option<&'a Value>,
    pub ours: Option<&'a Value>,
    pub theirs: Option<&'a Value>,
}

/// Whether a source change of a manual field escalates.
pub(crate) type ManualWhen = Arc<dyn Fn(ManualSides<'_>) -> bool + Send + Sync>;

/// A single-field aspect merged only by explicit resolution.
#[derive(Clone, Default)]
pub struct ManualField {
    pub(crate) when: Option<ManualWhen>,
    pub(crate) resolved_by: Option<AbilityId>,
}

impl fmt::Debug for ManualField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ManualField")
            .field("conditional", &self.when.is_some())
            .field("resolved_by", &self.resolved_by)
            .finish()
    }
}

impl ManualField {
    /// The field escalates on every change the source brings.
    pub fn new() -> Self {
        Self::default()
    }

    /// Escalates only when `when` holds over the field's three values.
    #[must_use]
    pub fn when(mut self, when: impl Fn(ManualSides<'_>) -> bool + Send + Sync + 'static) -> Self {
        self.when = Some(Arc::new(when));
        self
    }

    /// Resolving its escalation needs `ability` on the row.
    #[must_use]
    pub fn resolved_by(mut self, ability: AbilityId) -> Self {
        self.resolved_by = Some(ability);
        self
    }

    pub fn resolution_ability(&self) -> Option<AbilityId> {
        self.resolved_by
    }

    /// Whether the source's change of this field escalates, over its
    /// aspect's three cells; `open` is whether the field is disclosed
    /// whenever its row is, which a predicate needs to be decided at all.
    /// A clear and an absence differ as cells, so clearing escalates.
    pub(crate) fn escalates(
        &self,
        (base, ours, theirs): (Option<&[Value]>, Option<&[Value]>, Option<&[Value]>),
        open: bool,
    ) -> bool {
        if base == theirs || ours == theirs {
            return false;
        }
        let sides = ManualSides {
            base: base.and_then(<[Value]>::first),
            ours: ours.and_then(<[Value]>::first),
            theirs: theirs.and_then(<[Value]>::first),
        };
        match (&self.when, open) {
            (None, _) | (Some(_), false) => true,
            (Some(when), true) => when(sides),
        }
    }
}

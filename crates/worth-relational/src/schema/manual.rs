//! Fields never merged automatically. A change the source of a merge brings
//! to a manual field — one-sided or not — escalates the row to an explicit
//! resolution, unless the field's predicate, given the base, target
//! ("ours") and source ("theirs") values, lets it merge by its ordinary
//! rule. A predicate is decided only over an open field: a value disclosure
//! may withhold from the merger is never evaluated, and escalates.

use std::fmt;
use std::sync::Arc;

use worth_authz::AbilityId;
use worth_value::Value;

/// One manual field's three values in a merge; `None` where the row is
/// absent on that side.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug)]
pub struct ManualSides<'a> {
    pub base: Option<&'a Value>,
    pub ours: Option<&'a Value>,
    pub theirs: Option<&'a Value>,
}

/// Whether a source change of a manual field escalates.
pub(crate) type ManualWhen = Arc<dyn Fn(ManualSides<'_>) -> bool + Send + Sync>;

/// A field of a fields aspect merged only by explicit resolution.
#[derive(Clone)]
pub struct ManualField {
    pub(crate) index: u32,
    pub(crate) when: Option<ManualWhen>,
    pub(crate) resolved_by: Option<AbilityId>,
}

impl fmt::Debug for ManualField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ManualField")
            .field("index", &self.index)
            .field("conditional", &self.when.is_some())
            .field("resolved_by", &self.resolved_by)
            .finish()
    }
}

impl ManualField {
    /// Field `index` escalates on every change the source brings.
    pub fn new(index: u32) -> Self {
        Self {
            index,
            when: None,
            resolved_by: None,
        }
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

    pub fn index(&self) -> u32 {
        self.index
    }

    pub fn resolution_ability(&self) -> Option<AbilityId> {
        self.resolved_by
    }

    /// Whether the source's change of this field escalates, over the
    /// row's three cells; `open` is whether the field is disclosed
    /// whenever its row is, which a predicate needs to be decided at all.
    pub(crate) fn escalates(
        &self,
        (base, ours, theirs): (Option<&[Value]>, Option<&[Value]>, Option<&[Value]>),
        open: bool,
    ) -> bool {
        let at = usize::try_from(self.index).unwrap_or(usize::MAX);
        let sides = ManualSides {
            base: base.and_then(|row| row.get(at)),
            ours: ours.and_then(|row| row.get(at)),
            theirs: theirs.and_then(|row| row.get(at)),
        };
        if sides.base == sides.theirs || sides.ours == sides.theirs {
            return false;
        }
        match (&self.when, open) {
            (None, _) | (Some(_), false) => true,
            (Some(when), true) => when(sides),
        }
    }
}

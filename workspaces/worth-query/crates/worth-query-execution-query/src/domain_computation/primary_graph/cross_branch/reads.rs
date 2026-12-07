//! Platform reads of an installed projection. Applications never name these
//! traits: principals read results through the ability-checked global session
//! surface, and global deletions consult the projection's custody.
use super::declared::{Key, Output};
use super::engine::{denial, reduce, WorthQueryCrossBranchProjection};
use std::num::NonZeroUsize;
use std::panic::RefUnwindSafe;
use std::sync::Arc;
use std::sync::TryLockError;
use worth_foundational::facade::AspectValue;
use worth_query_declaration::facade::cross_branch_projection::{
    CrossBranchInvariantRefusal, WorthCrossBranchProjectionSpec,
};
use worth_runtime_world::facade::{GlobalRelationalWorld, HeadMoveDenial};

/// A unique global field by `(entity, aspect, field)`.
pub(crate) type KeyField = (&'static str, &'static str, &'static str);

/// One key's Home-wide result: the active branches referencing it and its
/// reduced output at the global revision current when read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrossBranchKeyResult<O> {
    pub referenced_by: usize,
    pub output: Option<O>,
}

pub trait CrossBranchProjectionReads {
    type Projection: WorthCrossBranchProjectionSpec;

    /// The unique global field `(entity, aspect, field)` naming `key`'s
    /// record and the stored value naming the key, if the projection is keyed.
    fn key_record(&self, key: &Key<Self::Projection>) -> Option<(KeyField, AspectValue)>;

    /// Whether the projection is installed on the Home whose global records
    /// are `world`, and so judges that Home's head moves.
    fn installed_on(&self, world: &GlobalRelationalWorld) -> bool;

    /// Reads `key` from the installed heads. The caller has already decided
    /// that the reader may see it.
    fn read_key(
        &self,
        key: &Key<Self::Projection>,
    ) -> Result<CrossBranchKeyResult<Output<Self::Projection>>, CrossBranchInvariantRefusal>
    where
        Output<Self::Projection>: Send;
}

impl<P: WorthCrossBranchProjectionSpec> CrossBranchProjectionReads
    for WorthQueryCrossBranchProjection<P>
{
    type Projection = P;

    fn installed_on(&self, world: &GlobalRelationalWorld) -> bool {
        self.state()
            .installed
            .as_ref()
            .is_some_and(|installed| installed.admitting && installed.global.reads(world))
    }

    fn key_record(&self, key: &Key<P>) -> Option<(KeyField, AspectValue)> {
        let scope = self.key_scope.as_ref()?;
        let field = (scope.entity(), scope.aspect(), scope.field());
        Some((field, scope.encode(key)?))
    }

    fn read_key(
        &self,
        key: &Key<P>,
    ) -> Result<CrossBranchKeyResult<Output<P>>, CrossBranchInvariantRefusal>
    where
        Output<P>: Send,
    {
        let (referenced_by, contributions, port) = {
            let state = self.state();
            let rebuild = || denial(HeadMoveDenial::RebuildRequired);
            let heads = state.heads.as_ref().ok_or_else(rebuild)?;
            let installed = state.installed.as_ref().ok_or_else(rebuild)?;
            (
                heads.reachability().referenced_by(key),
                heads.contributions(key),
                Arc::clone(&installed.global),
            )
        };
        let mut output = None;
        port.with_global(&mut |global| {
            output = reduce::<P>(key, contributions.clone(), global);
            Ok(())
        })?;
        Ok(CrossBranchKeyResult {
            referenced_by,
            output,
        })
    }
}

/// Why a global record could not be pinned for deletion.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CrossBranchCustodyDenial {
    /// A head move is being judged or settled; retry.
    Busy,
    /// The projection must be rebuilt before it can vouch for any key.
    Unavailable,
    StillReferencedByBranches(NonZeroUsize),
}

/// Releases a pinned key when dropped.
#[must_use = "the key stays pinned until the pin drops"]
pub struct CrossBranchCustodyPin(Option<Box<dyn FnOnce() + Send>>);

impl Drop for CrossBranchCustodyPin {
    fn drop(&mut self) {
        if let Some(release) = self.0.take() {
            release();
        }
    }
}

/// Global records whose unique field names a projection key are in the
/// custody of the branches referencing that key.
pub trait CrossBranchCustody: std::fmt::Debug + Send + Sync + RefUnwindSafe {
    fn key_scope_names(&self) -> Option<KeyField>;

    /// Pins the key `value` names unreferenced until the pin drops, so no
    /// head move can reference it meanwhile. Never blocks: a contended
    /// projection refuses with `Busy`. A value naming no key pins nothing.
    fn try_pin(
        &self,
        value: &AspectValue,
    ) -> Result<Option<CrossBranchCustodyPin>, CrossBranchCustodyDenial>;
}

impl<P: WorthCrossBranchProjectionSpec + Send + Sync + 'static> CrossBranchCustody
    for WorthQueryCrossBranchProjection<P>
{
    fn key_scope_names(&self) -> Option<KeyField> {
        let scope = self.key_scope.as_ref()?;
        Some((scope.entity(), scope.aspect(), scope.field()))
    }

    fn try_pin(
        &self,
        value: &AspectValue,
    ) -> Result<Option<CrossBranchCustodyPin>, CrossBranchCustodyDenial> {
        use CrossBranchCustodyDenial as Denial;
        let Some(key) = self
            .key_scope
            .as_ref()
            .and_then(|scope| scope.decode(value))
        else {
            return Ok(None);
        };
        let mut state = match self.state.try_lock() {
            Ok(state) => state,
            Err(TryLockError::WouldBlock) => return Err(Denial::Busy),
            Err(TryLockError::Poisoned(state)) => state.into_inner(),
        };
        let heads = state.heads.as_mut().ok_or(Denial::Unavailable)?;
        match heads.pin_unreferenced(key.clone()) {
            Ok(()) => {}
            Err(HeadMoveDenial::EpochConflict) => return Err(Denial::Busy),
            Err(cause) => {
                return Err(cause
                    .still_referenced_by()
                    .map_or(Denial::Unavailable, Denial::StillReferencedByBranches))
            }
        }
        let owner = self.this.clone();
        Ok(Some(CrossBranchCustodyPin(Some(Box::new(move || {
            let Some(owner) = owner.upgrade() else {
                return;
            };
            if let Some(heads) = owner.state().heads.as_mut() {
                heads.unpin(&key);
            }
        })))))
    }
}

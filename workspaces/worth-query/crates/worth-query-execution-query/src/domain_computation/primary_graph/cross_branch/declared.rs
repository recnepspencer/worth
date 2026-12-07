//! What a Home installs with one projection: its invariants, the global record
//! its key names, and the handler told when a key becomes unreferenced.
use std::panic::RefUnwindSafe;
use worth_foundational::facade::AspectValue;
use worth_query_declaration::facade::application_schema::fragment::{
    Fragment, Global, RecordSelection,
};
use worth_query_declaration::facade::application_schema::{
    ApplicationReadableScalarValueBinding, ApplicationScalarValueBinding,
};
use worth_query_declaration::facade::cross_branch_projection::{
    CrossBranchGlobal, CrossBranchInvariantRefusal, CrossBranchProjectionChange,
    WorthCrossBranchProjectionSpec, WorthQueryCrossBranchInvariant,
};

pub(crate) type Key<P> = <P as WorthCrossBranchProjectionSpec>::Key;
pub(crate) type Output<P> = <P as WorthCrossBranchProjectionSpec>::Output;
pub(crate) type ReclaimHandler<P> = Box<dyn Fn(&Key<P>) + Send + Sync + RefUnwindSafe>;

pub(crate) trait ErasedInvariant<P: WorthCrossBranchProjectionSpec>:
    Send + Sync + RefUnwindSafe
{
    fn admit(
        &self,
        changes: &[CrossBranchProjectionChange<Key<P>, Output<P>>],
        global: &CrossBranchGlobal<'_>,
    ) -> Result<(), CrossBranchInvariantRefusal>;
}

impl<P, I> ErasedInvariant<P> for I
where
    P: WorthCrossBranchProjectionSpec,
    I: WorthQueryCrossBranchInvariant<Projection = P> + RefUnwindSafe,
{
    fn admit(
        &self,
        changes: &[CrossBranchProjectionChange<Key<P>, Output<P>>],
        global: &CrossBranchGlobal<'_>,
    ) -> Result<(), CrossBranchInvariantRefusal> {
        WorthQueryCrossBranchInvariant::admit(self, changes, global)
    }
}

/// The unique global field whose value is a projection key. Its entity is the
/// scope of the projection's declared ability.
pub(crate) struct CrossBranchKeyScope<K> {
    entity: &'static str,
    aspect: &'static str,
    field: &'static str,
    encode: fn(&K) -> Option<AspectValue>,
    decode: fn(&AspectValue) -> Option<K>,
}

impl<K> CrossBranchKeyScope<K> {
    pub(crate) const fn entity(&self) -> &'static str {
        self.entity
    }

    pub(crate) const fn aspect(&self) -> &'static str {
        self.aspect
    }

    pub(crate) const fn field(&self) -> &'static str {
        self.field
    }

    /// The stored value naming `key`; `None` if the key cannot be stored.
    pub(crate) fn encode(&self, key: &K) -> Option<AspectValue> {
        (self.encode)(key)
    }

    /// The key a stored value names; `None` if it names no key.
    pub(crate) fn decode(&self, value: &AspectValue) -> Option<K> {
        (self.decode)(value)
    }
}

/// Collects what is installed with one projection.
pub struct CrossBranchInvariants<P: WorthCrossBranchProjectionSpec> {
    pub(crate) invariants: Vec<Box<dyn ErasedInvariant<P>>>,
    pub(crate) key_scope: Option<CrossBranchKeyScope<Key<P>>>,
    pub(crate) reclaim: Option<ReclaimHandler<P>>,
}

impl<P: WorthCrossBranchProjectionSpec> Default for CrossBranchInvariants<P> {
    fn default() -> Self {
        Self {
            invariants: Vec::new(),
            key_scope: None,
            reclaim: None,
        }
    }
}

impl<P: WorthCrossBranchProjectionSpec> CrossBranchInvariants<P> {
    #[must_use]
    pub fn with<I>(mut self, invariant: I) -> Self
    where
        I: WorthQueryCrossBranchInvariant<Projection = P> + RefUnwindSafe,
    {
        self.invariants.push(Box::new(invariant));
        self
    }

    /// Names the global record each key belongs to: the record whose unique
    /// `field` holds the key. A principal reads a key's cross-branch result
    /// only while holding the projection's ability on that record, and the
    /// record cannot be deleted while any live branch references its key.
    /// Without it, no principal can read the projection's results.
    #[must_use]
    pub fn keyed_by<F>(mut self, field: F) -> Self
    where
        F: RecordSelection<Value = Key<P>>,
        F::Fragment: Fragment<Truth = Global>,
    {
        self.key_scope = Some(CrossBranchKeyScope {
            entity: field.entity(),
            aspect: field.aspect(),
            field: field.field(),
            encode: encode_key::<F>,
            decode: decode_key::<F>,
        });
        self
    }

    /// Told each key whose Home-wide reference count fell from one or more to
    /// zero, after the head move that released it publishes. It runs on the
    /// settling thread and must not block or move heads. Reopening a Home
    /// does not repeat notifications; the live count stays authoritative.
    #[must_use]
    pub fn on_reclaim(
        mut self,
        handler: impl Fn(&Key<P>) + Send + Sync + RefUnwindSafe + 'static,
    ) -> Self {
        self.reclaim = Some(Box::new(handler));
        self
    }
}

fn encode_key<F: RecordSelection>(key: &F::Value) -> Option<AspectValue> {
    <F::Binding as ApplicationScalarValueBinding>::encode(key).ok()
}

fn decode_key<F: RecordSelection>(value: &AspectValue) -> Option<F::Value> {
    <F::Binding as ApplicationReadableScalarValueBinding>::decode(value).ok()
}

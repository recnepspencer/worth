//! One fresh transaction for heterogeneous, replayable, latest-basis inputs.
//! Only the write attempts are scoped to an item. The relational read set,
//! created rows and settlement remain on the same transaction throughout.
use super::{Draft, InstalledAction, Repeat};
use crate::Error;
use worth_id::EntityId;
use worth_query_decl::lowering::{
    Action, ActionDecl, BatchPolicy, Batchable, Declares, Latest, ProgramScope, WorthAction,
};
use worth_query_decl::ScopeKey;

pub(super) enum BatchRoot {}
impl WorthAction for BatchRoot {
    type Basis = Latest;
    type Subject = EntityId;
    const ACTION: ActionDecl = ActionDecl::new("worth.batch", 1);
    fn subject(&self, _: EntityId) -> EntityId {
        match *self {}
    }
}

pub(super) type Requirement = Option<(worth_authz::Ability, EntityId)>;
type Apply<P> = Box<dyn Fn(&mut Draft<'_, P, BatchRoot>, ScopeKey) -> Result<Requirement, Error>>;

/// A sequence of installed actions submitted together with [`Session::batch`](crate::Session::batch).
pub struct Batch<P: ProgramScope> {
    scope: ScopeKey,
    items: Vec<(ActionDecl, Apply<P>)>,
}
impl<P: ProgramScope> Default for Batch<P> {
    fn default() -> Self {
        Self {
            scope: ScopeKey::DEFAULT,
            items: Vec::new(),
        }
    }
}
impl<P: ProgramScope> Batch<P> {
    /// Choose the birth scope for rows without a declared placement.
    #[must_use]
    pub fn placed_in(mut self, scope: ScopeKey) -> Self {
        self.scope = scope;
        self
    }
    /// Store the canonical input once so every OCC retry runs identical items.
    pub fn push<A>(&mut self, action: A)
    where
        A: InstalledAction<P, Refusal = Error> + BatchPolicy,
        A::Admission: Batchable<A>,
        P: Declares<Action, A>,
    {
        let slots = action.into_slots();
        self.items.push((
            A::ACTION,
            Box::new(move |draft, scope| {
                let input = A::from_slots(slots.as_ref().map_err(Clone::clone)?)?;
                let (_, requirement) = draft.apply_subaction(input, scope)?;
                super::confine::confine(draft.inner.core, &A::ACTION, draft.inner.log)?;
                draft.inner.log.fields.wrote.clear();
                Ok(requirement)
            }),
        ));
    }
}
impl<P: ProgramScope> Batch<P> {
    pub(crate) fn execute<T: From<(Vec<EntityId>, Option<worth_home::Receipt>)>>(
        self,
        core: &std::sync::Arc<crate::home::Core>,
        resources: &P::Resources,
        (branch, reader): (worth_id::BranchId, worth_relational::Reader),
        principal: EntityId,
        staging: Option<super::preview::Staging<'_, Vec<EntityId>, T, Error>>,
    ) -> Result<T, Error> {
        let batch = self;
        super::act(
            core,
            resources,
            (branch, reader),
            (principal, None, None),
            None,
            worth_query_runtime::plan_intent(
                core.program.name(),
                BatchRoot::ACTION,
                principal,
                &[],
                None,
                None,
            ),
            Repeat::Fresh,
            None,
            &mut |draft: &mut Draft<'_, P, BatchRoot>| {
                draft.inner.log.fields.birth_order = Some(Vec::new());
                let mut basis = Some(Vec::with_capacity(batch.items.len()));
                for (index, (decl, apply)) in batch.items.iter().enumerate() {
                    let mut run = || {
                        if super::action::sends_effects(decl) && core.speculative(branch)? {
                            return Err(worth_query_runtime::error_from_inner(
                                worth_query_runtime::ErrorInner::SpeculativeEffect {
                                    action: decl.name(),
                                },
                            ));
                        }
                        draft.inner.log.effects_admitted = super::action::sends_effects(decl);
                        apply(draft, batch.scope)
                    };
                    let result = run();
                    basis =
                        worth_query_runtime::batch_basis_join(basis, result.as_ref().ok().copied());
                    if basis.is_none() {
                        let source = result.err().unwrap_or_else(|| {
                            Error::unsupported("batch", "batch admission failed")
                        });
                        return Err(worth_query_runtime::error_from_inner(
                            worth_query_runtime::ErrorInner::BatchItem { index, source },
                        ));
                    }
                }
                for (ability, subject) in basis.into_iter().flatten().flatten() {
                    draft.inner.tx.require(ability, subject);
                }
                Ok(draft
                    .inner
                    .log
                    .fields
                    .birth_order
                    .take()
                    .unwrap_or_default())
            },
            staging,
        )
    }
}

/// Collect installed actions in evaluation order, without a blanket Vec impl.
#[macro_export]
macro_rules! batch {
    ($($action:expr),+ $(,)?) => {{
        let mut batch=$crate::Batch::default();
        $(batch.push($action);)+
        batch
    }};
}

use super::*;
use worth_runtime_world::facade::GlobalRelationalRead;

impl<'session, 'home, S: ApplicationSchema, P> SessionGlobal<'session, 'home, S, P> {
    pub fn snapshot(
        &self,
    ) -> Result<GlobalSnapshotReader<'session, 'home, S, P>, SessionGlobalDenial> {
        let app = self.app()?;
        let principal = self.session.call_principal();
        self.environment(&principal)?;
        let selected = app.world().snapshot().map_err(GlobalQueryDenial::from)?;
        Ok(GlobalSnapshotReader {
            session: self.session,
            selected,
            app,
        })
    }
}

/// A read pinned to the global revision observed when it was opened.
#[must_use = "the reader pins its revision until dropped"]
pub struct GlobalSnapshotReader<'session, 'home, S: ApplicationSchema, P> {
    session: &'session WorthQueryHostSession<'home, S, P>,
    selected: GlobalRelationalRead<'home>,
    app: &'home GlobalQueryApplication<S>,
}

impl<S: ApplicationSchema, P> GlobalSnapshotReader<'_, '_, S, P> {
    pub const fn rev(&self) -> ExpectedSubstrateRev {
        self.selected.rev()
    }

    /// Reads a declared field from the record admitted by the global operation.
    pub fn field<B, F>(
        &self,
        scope: B::ScopeBinding,
        field: F,
    ) -> Result<GlobalFieldRead<F::Value>, SessionGlobalDenial>
    where
        B: ApplicationMutationBinding<S>,
        B::ScopeBinding: ApplicationMutationScopeResolution<S, B::PrincipalIdentity>,
        <ScopeField<S, B> as RecordSelection>::Fragment: Fragment<Truth = Global>,
        F: RecordSelection<Entity = <ScopeField<S, B> as RecordSelection>::Entity>,
        F::Fragment: Fragment<Truth = Global>,
    {
        use SessionGlobalDenial as Denial;
        let principal = self.session.call_principal();
        let global = self.session.global();
        let environment = global.environment(&principal)?;
        let forkers = environment
            .as_ref()
            .map_or(&[][..], |environment| environment.forkers());
        let request_scope = self.session.fresh_scope();
        self.session
            .with_funded_advancement(&request_scope, |phase| {
                let request = phase
                    .checked_execution_request_for(
                        self.session.home.graph_runtime().product_runtime(),
                    )
                    .map_err(Denial::Advancement)?;
                self.app
                    .read_field::<B, F>(&request, &self.selected, &principal, forkers, scope, field)
                    .map_err(Denial::from)
            })
            .map_err(Denial::Advancement)?
    }
}

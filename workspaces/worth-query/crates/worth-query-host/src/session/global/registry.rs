//! Lower the native registry commands emitted by the declaration macro.
use super::*;
use worth_query_declaration::facade::{
    application_schema::ApplicationRelationRef, authentication::WorthQueryExternalPrincipalIdentity,
};

impl<S: ApplicationSchema, P> SessionGlobal<'_, '_, S, P> {
    #[doc(hidden)]
    pub fn onboard_principal<B, R>(
        &self,
        input: B::Input,
        scope: B::ScopeBinding,
        directory: ApplicationRelationRef<
            S,
            R,
            B::Principal,
            <ScopeField<S, B> as RecordSelection>::Entity,
        >,
        external: WorthQueryExternalPrincipalIdentity,
        identity: B::PrincipalIdentity,
    ) -> Result<GlobalAction<S, B>, SessionGlobalDenial>
    where
        B: ApplicationMutationBinding<S>,
        <ScopeField<S, B> as RecordSelection>::Fragment: Fragment<Truth = Global>,
    {
        self.app()?
            .onboard_principal::<B, R>(input, scope, directory, external, identity)
            .map_err(SessionGlobalDenial::from)
    }

    #[doc(hidden)]
    pub fn set_principal_status<B, R>(
        &self,
        input: B::Input,
        scope: B::ScopeBinding,
        directory: ApplicationRelationRef<
            S,
            R,
            B::Principal,
            <ScopeField<S, B> as RecordSelection>::Entity,
        >,
        external: WorthQueryExternalPrincipalIdentity,
        enabled: bool,
    ) -> Result<GlobalAction<S, B>, SessionGlobalDenial>
    where
        B: ApplicationMutationBinding<S>,
        <ScopeField<S, B> as RecordSelection>::Fragment: Fragment<Truth = Global>,
    {
        self.app()?
            .set_principal_status::<B, R>(input, scope, directory, external, enabled)
            .map_err(SessionGlobalDenial::from)
    }
}

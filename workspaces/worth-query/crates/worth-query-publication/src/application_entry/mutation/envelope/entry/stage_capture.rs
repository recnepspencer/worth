//! An authored edit stage captures its typed entry after its predecessors.
use super::*;
impl<S, P, K, Prev, I, R, E, KeyMode> CaptureEditStages<S, P, K>
    for WithEditStage<Prev, TypedEntry<S, I, R, E, KeyMode>>
where
    Prev: CaptureEditStages<S, P, K>,
    E: super::super::source::EditStageSource<S, I>,
    S: ApplicationSchema,
    P: ApplicationProgramDefinition<S>,
    I: ApplicationMutationIntent<S> + Clone + Send + Sync + 'static,
    I::Binding: ApplicationMutationBinding<S> + ApplicationMutationAdmissionBinding<S>,
    <I::Binding as ApplicationMutationAdmissionBinding<S>>::Admission:
        crate::application_entry::mutation::authorization::WorthQueryBindingAdmission<
            S,
            I::Binding,
        >,
    <I::Binding as ApplicationMutationBinding<S>>::Input: Clone + Send + Sync,
    <I::Binding as ApplicationMutationBinding<S>>::Result: Send + Sync,
    <I::Binding as ApplicationMutationBinding<S>>::Denial: Send + Sync,
    <I::Binding as ApplicationMutationBinding<S>>::ScopeBinding: ApplicationMutationScopeResolution<
        S,
        <I::Binding as ApplicationMutationBinding<S>>::PrincipalIdentity,
    >,
    KeyMode: super::super::stage_key::EditStageKey<S, I::Binding, K>,
    <I::Binding as ApplicationMutationBinding<S>>::IdempotencyKey: Send + Sync,
    K: serde::Serialize + Send + Sync + 'static,
    R: EditStageOutputs<S, I::Binding>,
{
    fn entries<'list>(&'list self, entries: &mut Vec<&'list dyn EditEntry<S, P, K>>) {
        self.previous.entries(entries);
        entries.push(&self.stage);
    }
}

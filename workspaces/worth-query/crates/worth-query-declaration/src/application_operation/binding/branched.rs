use super::ApplicationMutationBinding;
use crate::application_schema::ApplicationSchema;

/// A mutation scoped to a record in a branch.
#[diagnostic::on_unimplemented(
    message = "this action cannot run on a branch session",
    note = "the action's scope must select a branched record",
    note = "submit a global action through the session's global handle"
)]
pub trait BranchedMutationBinding<S: ApplicationSchema>:
    ApplicationMutationBinding<S> + private::Sealed<S>
{
}

impl<S, B> BranchedMutationBinding<S> for B
where
    S: ApplicationSchema,
    B: ApplicationMutationBinding<S> + private::Sealed<S>,
{
}

mod private {
    use super::{ApplicationMutationBinding, ApplicationSchema};
    use crate::application_operation::ApplicationMutationScopeBinding;
    use crate::application_schema::fragment::{Branched, Fragment, RecordSelection};

    pub trait Sealed<S> {}

    impl<S, B> Sealed<S> for B
    where
        S: ApplicationSchema,
        B: ApplicationMutationBinding<S>,
        B::ScopeBinding: ApplicationMutationScopeBinding<
            S,
            Field: RecordSelection<Fragment: Fragment<Truth = Branched>>,
        >,
    {
    }
}

//! What a declared recipe function may return: the recipe, or its refusal.
use super::{ApplicationDerivedRelation, ApplicationDerivedRelationDefinitionDenial as Denial};

/// A recipe, or a `Result` of one whose construction itself was checked, such
/// as [`ApplicationDerivedRelation::carrier_case`].
pub trait ApplicationDerivedRelationRecipe<S, F, T>: sealed::Sealed {
    #[doc(hidden)]
    fn into_recipe(self) -> Result<ApplicationDerivedRelation<S, F, T>, Denial>;
}

impl<S, F, T> ApplicationDerivedRelationRecipe<S, F, T> for ApplicationDerivedRelation<S, F, T> {
    fn into_recipe(self) -> Result<ApplicationDerivedRelation<S, F, T>, Denial> {
        Ok(self)
    }
}

impl<S, F, T> ApplicationDerivedRelationRecipe<S, F, T>
    for Result<ApplicationDerivedRelation<S, F, T>, Denial>
{
    fn into_recipe(self) -> Result<ApplicationDerivedRelation<S, F, T>, Denial> {
        self
    }
}

mod sealed {
    use super::{ApplicationDerivedRelation, Denial};

    pub trait Sealed {}
    impl<S, F, T> Sealed for ApplicationDerivedRelation<S, F, T> {}
    impl<S, F, T> Sealed for Result<ApplicationDerivedRelation<S, F, T>, Denial> {}
}

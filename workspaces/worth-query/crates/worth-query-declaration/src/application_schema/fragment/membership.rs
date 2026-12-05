//! Tuple position is inferred from a value marker, never authored by a caller.

use std::marker::PhantomData;

#[diagnostic::on_unimplemented(
    message = "`{Self}` is not an aspect or relation of entity/fragment `{Owner}`",
    note = "typed membership supports up to 16 members in one tuple; nest fragment members or split the declaration if needed"
)]
pub trait In<Members, Witness, Owner>: private::Sealed<Members, Witness, Owner> {}
impl<T, Members, Witness, Owner> In<Members, Witness, Owner> for T where
    T: private::Sealed<Members, Witness, Owner>
{
}
mod private {
    pub trait Sealed<Members, Witness, Owner> {}
}

#[doc(hidden)]
pub struct Position<const N: usize>(PhantomData<()>);
#[doc(hidden)]
pub struct NestedPosition<Outer, Inner>(PhantomData<(Outer, Inner)>);

/// Keeps the declaring entity path and the aspect position in one sealed witness.
#[doc(hidden)]
pub struct OwnedAspectPosition<EntityPosition, AspectPosition>(
    PhantomData<(EntityPosition, AspectPosition)>,
);
#[doc(hidden)]
pub struct ExtensionPosition<P>(PhantomData<P>);

impl<A, F: super::Fragment, E: super::Entity, EP, P, Kind>
    private::Sealed<F::Members, (OwnedAspectPosition<EP, P>, Kind), (F, E)> for A
where
    E: In<F::Members, EP, F>,
    A: In<E::Aspects, (P, Kind), E>,
{
}
impl<A, F, E: super::Entity, Members, Relations, P, Kind>
    private::Sealed<super::Extend<E, Members, Relations>, (ExtensionPosition<P>, Kind), (F, E)>
    for A
where
    Members: super::OptionalExtensionMembers<E>,
    A: In<Members, (P, Kind), E>,
{
}

mod cases;
mod relation;

macro_rules! tuple_positions {
    (@prefixes [$($done:ident:$position:literal),*];) => {};
    (@prefixes [$($done:ident:$position:literal),*];
        $member:ident:$next:literal $(, $rest:ident:$index:literal)*
    ) => {
        tuple_positions!($($done:$position,)* $member:$next);
        tuple_positions!(@prefixes [$($done:$position,)* $member:$next]; $($rest:$index),*);
    };
    ($($member:ident:$position:literal),+) => {
        tuple_positions!(@each (); $($member:$position),+);
    };
    (@each ($($before:ident,)*); $member:ident:$position:literal $(,$rest:ident:$next:literal)*) => {
        impl<$($before,)* $member, $($rest,)* Owner> private::Sealed<($($before,)* $member, $($rest,)*), (Position<$position>, super::lowering::RequiredWitness), Owner> for $member {}
        impl<$($before,)* $member, $($rest,)* Selected, InnerPosition, Kind, Owner> private::Sealed<($($before,)* $member, $($rest,)*), (NestedPosition<Position<$position>, InnerPosition>, Kind), Owner> for Selected
        where Selected: In<$member, (InnerPosition, Kind), Owner> {}
        impl<$($before,)* $member, $($rest,)* Owner> private::Sealed<($($before,)* Option<$member>, $($rest,)*), (Position<$position>, super::lowering::OptionalWitness), Owner> for $member {}
        impl<$($before,)* GroupType: super::OneOf, $($rest,)* Owner> private::Sealed<($($before,)* super::Exclusive<GroupType>, $($rest,)*), (Position<$position>, super::one_of::GroupWitness), Owner> for GroupType {}
        impl<$($before,)* GroupType: super::OneOf, $($rest,)* Owner> private::Sealed<($($before,)* Option<super::Exclusive<GroupType>>, $($rest,)*), (Position<$position>, super::one_of::OptionalGroupWitness), Owner> for GroupType {}
        impl<$($before,)* GroupType: super::OneOf, CaseType, CasePosition, $($rest,)* Owner> private::Sealed<($($before,)* super::Exclusive<GroupType>, $($rest,)*), (Position<$position>, super::one_of::CaseWitness<CasePosition>), Owner> for CaseType
        where CaseType: In<GroupType::Cases, CasePosition, Owner> {}
        impl<$($before,)* GroupType: super::OneOf, CaseType, CasePosition, $($rest,)* Owner> private::Sealed<($($before,)* Option<super::Exclusive<GroupType>>, $($rest,)*), (Position<$position>, super::one_of::OptionalCaseWitness<CasePosition>), Owner> for CaseType
        where CaseType: In<GroupType::Cases, CasePosition, Owner> {}
        impl<$($before,)* R, Members, $($rest,)* Owner> private::Sealed<($($before,)* super::WithAspects<R, Members>, $($rest,)*), (Position<$position>, super::PayloadWitness<()>), Owner> for R {}
        impl<$($before,)* R, Members, $($rest,)*> super::PayloadMembers<R, (Position<$position>, super::PayloadWitness<()>)> for ($($before,)* super::WithAspects<R, Members>, $($rest,)*) { type Aspects = Members; }
        impl<$($before,)* $member, $($rest,)* Selected, InnerPosition, Kind> super::PayloadMembers<Selected, (NestedPosition<Position<$position>, InnerPosition>, Kind)> for ($($before,)* $member, $($rest,)*)
        where $member: super::PayloadMembers<Selected, (InnerPosition, Kind)> {
            type Aspects = <$member as super::PayloadMembers<Selected, (InnerPosition, Kind)>>::Aspects;
        }
        tuple_positions!(@each ($($before,)* $member,); $($rest:$next),*);
    };
    (@each ($($before:ident,)*);) => {};
}

tuple_positions!(@prefixes []; A:0, B:1, C:2, D:3, E:4, F:5, G:6, H:7,
    I:8, J:9, K:10, L:11, M:12, N:13, O:14, P:15);

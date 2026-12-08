use super::{
    lowering::{FragmentMember, FragmentWitness, Lowering},
    truth_requirements::ValidInTruth,
    Fragment, FragmentMembers, Global, NoBindings,
};
use crate::application_schema::{
    ApplicationSchema, ApplicationSchemaDeclaration, ApplicationSchemaDeclarationBuilder,
    ApplicationSchemaDeclarationDenial,
};

/// Lowers the schema root's disjoint list of global fragments.
#[doc(hidden)]
pub fn declare_global_fragments<S, Members, Witness>(
) -> Result<ApplicationSchemaDeclaration<S>, ApplicationSchemaDeclarationDenial>
where
    S: ApplicationSchema,
    Members: GlobalFragments<S, Witness>,
    Members::TruthRequirements: ValidInTruth<Global>,
{
    let declaration = Members::declare()?;
    if declaration.declares_secret_fields() {
        return Err(ApplicationSchemaDeclarationDenial::InvalidRecord {
            path: format!("{}.global_fragments", S::NAME),
        });
    }
    Ok(declaration)
}

/// Only global fragments belong in the application-wide declaration.
#[doc(hidden)]
pub trait GlobalFragments<S: ApplicationSchema, Witness> {
    type TruthRequirements;

    fn declare() -> Result<ApplicationSchemaDeclaration<S>, ApplicationSchemaDeclarationDenial>
    where
        Self::TruthRequirements: ValidInTruth<Global>;
}

macro_rules! global_fragments {
    ($($fragment:ident: $witness:ident),+) => {
        impl<S, $($fragment, $witness),+> GlobalFragments<S, ($($witness,)+)> for ($($fragment,)+)
        where
            S: ApplicationSchema,
            $(
                $fragment: Fragment,
                $fragment::Members: FragmentMembers<S, $fragment::Bindings, $witness>,
            )+
        {
            type TruthRequirements = ($(
                <$fragment as FragmentMember<S, NoBindings, FragmentWitness<$witness>>>::TruthRequirements,
            )+);

            fn declare() -> Result<ApplicationSchemaDeclaration<S>, ApplicationSchemaDeclarationDenial> {
                let mut lowering = Lowering::root(S::NAME)?;
                let builder = ApplicationSchemaDeclarationBuilder::for_schema();
                $(
                    let builder = <$fragment as FragmentMember<S, NoBindings, FragmentWitness<$witness>>>
                        ::lower(builder, S::NAME, &mut lowering)?;
                )+
                $(
                    let builder = <$fragment as FragmentMember<S, NoBindings, FragmentWitness<$witness>>>
                        ::lower_extensions(builder, S::NAME, &mut lowering)?;
                )+
                builder.build()
            }
        }
    };
}

global_fragments!(A: WA);
global_fragments!(A: WA, B: WB);
global_fragments!(A: WA, B: WB, C: WC);
global_fragments!(A: WA, B: WB, C: WC, D: WD);
global_fragments!(A: WA, B: WB, C: WC, D: WD, E: WE);
global_fragments!(A: WA, B: WB, C: WC, D: WD, E: WE, F: WF);
global_fragments!(A: WA, B: WB, C: WC, D: WD, E: WE, F: WF, G: WG);
global_fragments!(A: WA, B: WB, C: WC, D: WD, E: WE, F: WF, G: WG, H: WH);

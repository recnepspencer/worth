//! What a program lists is what it installs: `Declares` is proven for each
//! listed declaration, and a list naming anything else is refused before a
//! home opens on it.

use std::sync::Arc;
use worth_query_decl::lowering::{
    ChangedKey, Declares, Effect, Entity, Producer, Rule, WorthEntity, WorthInvariant,
    WorthProducer,
};
use worth_query_decl::{
    __macro::Listing, __macro::Member, lowering::Behind, lowering::EffectDecl, lowering::FaceOf,
    lowering::ProducerDecl, lowering::ProgramParts, lowering::ProgramScope, worth_program,
    BranchAuthorization, EntityRef, Error, ProgramDecl, RebacPolicy, Scope, ScopeRows, Violation,
    WorthBinaryValue, WorthEntity, WorthProgram, WorthRecord,
};

#[derive(WorthEntity)]
#[worth(name = "cell.body")]
pub struct Body {
    pub volume: i64,
}

macro_rules! rules {
    ($($vis:vis $rule:ident on $entity:ident as $name:literal;)*) => {$(
        $vis struct $rule;
        impl ::worth_query_decl::__macro::WorthDeclaration for $rule {
            type Kind = ::worth_query_decl::lowering::Rule;
            type Binding = ::worth_query_decl::__macro::ManualBound;
            const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
                ::worth_query_decl::__macro::ProgramEntry::Rule(::worth_query_decl::lowering::RuleDecl::of::<Self>());
        }
        impl WorthInvariant for $rule {
            const NAME: &'static str = $name;
            type Entity = $entity;
            fn prepare_scope(_: ChangedKey<'_, $entity>) -> Scope<$entity> {
                Scope::table()
            }
            fn check(_: &Scope<$entity>, _: ScopeRows<'_, $entity>) -> Result<(), Violation> {
                Ok(())
            }
        }
    )*};
}
rules! {
    pub Closed on Body as "cell.closed";
    pub Unchecked on Body as "cell.closed";
}

/// Listed like any other: a private module hides no type from the list.
mod private {
    use super::*;

    #[derive(WorthEntity)]
    #[worth(name = "cell.draft")]
    pub struct Draft {
        pub volume: i64,
    }
    rules! {
        pub Drafted on Draft as "cell.drafted";
    }
}
use private::{Draft, Drafted};

pub struct Exported;
impl ::worth_query_decl::__macro::WorthDeclaration for Exported {
    type Kind = ::worth_query_decl::lowering::Effect;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Effect(EffectDecl::of::<Self>());
}

/// The same persisted row as [`Body`], under another type.
#[derive(WorthEntity)]
#[worth(name = "cell.body")]
pub struct Shadow {
    pub volume: i64,
}

/// Producers handing over the declaration of `cell.area` under
/// outputs of their own.
macro_rules! producers {
    ($($producer:ident of $output:ty, declared of $declared:ty;)*) => {$(
        pub struct $producer;
        impl ::worth_query_decl::__macro::WorthDeclaration for $producer {
            type Kind = ::worth_query_decl::lowering::Producer;
            type Binding = ::worth_query_decl::__macro::ManualBound;
            const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
                ::worth_query_decl::__macro::ProgramEntry::Producer(
                    <Self as ::worth_query_decl::lowering::WorthProducer>::PRODUCER,
                );
        }
        impl worth_query_decl::lowering::QuestionSpec for $producer {
            type Question = EntityRef<Body>;
        }
        impl WorthProducer for $producer {
            type Refusal = worth_query_decl::lowering::NoRefusal;
            type Output = $output;
            const PRODUCER: ProducerDecl =
                ProducerDecl::new::<$declared>("cell.area", 1)
                    .question::<EntityRef<Body>>().reads(&[worth_query_decl::lowering::Read::Field(Body::VOLUME.id())]);
        }
    )*};
}
producers! {
    Area of i64, declared of i64;
    Retyped of bool, declared of i64;
    SharedText of Arc<str>, declared of String;
    ShadowRow of EntityRef<Shadow>, declared of EntityRef<Body>;
}

worth_program! {
    pub struct Cells;
    name: "cells",



    declare: [Body, Draft, Closed, Drafted, Exported, Area],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// The whole of a program only this crate can name, and what it publishes.
mod kept {
    use super::*;

    #[derive(WorthRecord)]
    #[worth(name = "cell.tally", key(slot))]
    pub(crate) struct Tally {
        pub(crate) slot: u64,
    }

    worth_program! {
        pub(crate) struct Whole;
        name: "cells",
        version: 3,


    declare: [Body, Tally],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }
}

worth_program! {
    pub struct Face;
    face_of: kept::Whole,
    declare: [Body],
}

worth_program! {
    pub struct Overstated;
    face_of: kept::Whole,
    declare: [Body, Draft],
}

macro_rules! hand_written {
    ($($program:ident: $parts:expr, $declared:ty;)*) => {$(
        struct $program;
        impl ProgramScope for $program {
            const OWN: ProgramParts = $parts;
            type Declared = $declared;
            type Kind = worth_query_decl::__macro::ScopeKind<true>;
            type Parts = (((Member<Self>,),),);
            type ResourceSlots = ();
            type Resources = ();
            fn finalize_resources(_: Self::ResourceSlots) -> Result<Self::Resources, &'static str> {
                Ok(())
            }
        }
        impl WorthProgram for $program {
            const NAME: &'static str = "cells";
            const VERSION: u16 = 1;
            fn authorization() -> BranchAuthorization {
                BranchAuthorization::all_from(RebacPolicy::new())
            }
        }
    )*};
}

macro_rules! producing {
    ($($program:ident: $producer:ident;)*) => {$(
        worth_program! {
            struct $program;
            name: "cells",


    declare: [Body, $producer],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
        }
    )*};
}
producing! {
    ListsRetyped: Retyped;
    ListsSharedText: SharedText;
    ListsShadowRow: ShadowRow;
}

type Blank = Row<(), ()>;
type Row<A, B> = (A, B, (), (), (), (), (), (), (), (), (), (), (), (), (), ());
type Listings<A, B> = Row<Row<Row<A, B>, Blank>, Blank>;

const BODY: ProgramParts = ProgramParts::new().entities(&[Body::ENTITY]);

hand_written! {
    Empty: ProgramParts::new(), <Cells as ProgramScope>::Declared;
    RuleLeftOut: BODY, Listings<Listing<Entity, Body>, Listing<Rule, Closed>>;
    RuleReplaced: BODY.rules(&[worth_query_decl::lowering::RuleDecl::of::<Unchecked>()]),
        Listings<Listing<Entity, Body>, Listing<Rule, Closed>>;
    EffectLeftOut: BODY, Listings<Listing<Entity, Body>, Listing<Effect, Exported>>;
    EffectReplaced: BODY.effects(&[EffectDecl::of::<Closed>()]),
        Listings<Listing<Entity, Body>, Listing<Effect, Exported>>;
    EffectInstalled: BODY.effects(&[EffectDecl::of::<Exported>()]),
        Listings<Listing<Entity, Body>, Listing<Effect, Exported>>;
    EffectInstalledTwice:
        BODY.effects(&[EffectDecl::of::<Exported>(), EffectDecl::of::<Exported>()]),
        Listings<Listing<Entity, Body>, Listing<Effect, Exported>>;
    ListedTwice: BODY, Listings<Listing<Entity, Body>, Listing<Entity, Body>>;
    EffectListedTwice: BODY.effects(&[EffectDecl::of::<Exported>()]),
        Listings<Listing<Effect, Exported>, Listing<Effect, Exported>>;
}

#[test]
fn a_listed_declaration_is_proven_and_installed_wherever_its_type_is_visible() {
    fn proven<P>() -> Result<ProgramDecl, Error>
    where
        P: WorthProgram + Declares<Entity, Body> + Declares<Entity, Draft>,
        P: Declares<Rule, Closed> + Declares<Rule, Drafted>,
        P: Declares<Producer, Area> + Declares<Effect, Exported>,
    {
        ProgramDecl::of::<P>()
    }
    let program = proven::<Cells>().unwrap();
    let rules = program.parts().rules.iter().map(|rule| rule.name());
    assert_eq!(rules.collect::<Vec<_>>(), ["cell.closed", "cell.drafted"]);
    assert!(program.schema("cell.draft").is_some());
    assert_eq!(
        program.parts().effects,
        [EffectDecl::of::<Exported>()].as_slice()
    );
    assert!(ProgramDecl::of::<EffectInstalled>().is_ok());
}

#[test]
fn a_public_face_is_the_program_behind_it_and_lists_only_what_that_installs() {
    fn fronts<P: FaceOf<Behind<Q>> + Declares<Entity, Body>, Q>() {}
    fronts::<Face, kept::Whole>();
    let (face, whole) = (
        ProgramDecl::of::<Face>().unwrap(),
        ProgramDecl::of::<kept::Whole>().unwrap(),
    );
    let identity = |program: &ProgramDecl| (program.name(), program.version());
    assert_eq!(identity(&face), ("cells", 3));
    assert_eq!(identity(&whole), identity(&face));
    assert_eq!(face.parts().records, whole.parts().records);
    assert!(face.schema("cell.tally").is_some());
    assert!(face.installs::<kept::Whole>().is_ok());
    refused_for(
        ProgramDecl::of::<Overstated>(),
        "cell.draft",
        "does not install",
    );
}

fn refused_for(program: Result<ProgramDecl, Error>, name: &str, why: &str) {
    match program {
        Err(Error::InvalidDeclaration { item, reason }) => {
            assert_eq!(item, name);
            assert!(reason.contains(why), "{reason}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_program_listing_what_its_parts_leave_out_is_refused() {
    let refused = |program, name: &str| refused_for(program, name, "does not install");
    refused(ProgramDecl::of::<Empty>(), "cell.body");
    refused(ProgramDecl::of::<RuleLeftOut>(), "cell.closed");
    // A rule of the same name that checks nothing does not stand in.
    refused(ProgramDecl::of::<RuleReplaced>(), "cell.closed");
    let exported = std::any::type_name::<Exported>();
    refused(ProgramDecl::of::<EffectLeftOut>(), exported);
    refused(ProgramDecl::of::<EffectReplaced>(), exported);
}

#[test]
fn a_program_listing_one_declaration_for_two_types_is_refused() {
    assert!(matches!(
        ProgramDecl::of::<ListedTwice>(),
        Err(Error::DuplicateName { name }) if name == "cell.body"
    ));
    assert!(matches!(
        ProgramDecl::of::<EffectListedTwice>(),
        Err(Error::DuplicateName { name }) if name.ends_with("::Exported")
    ));
}

#[test]
fn a_program_installing_one_effect_twice_is_refused() {
    refused_for(
        ProgramDecl::of::<EffectInstalledTwice>(),
        "effects",
        "installed twice",
    );
}

#[test]
fn a_producer_whose_output_is_not_its_declarations_is_refused() {
    let why = "not its declaration's";
    refused_for(ProgramDecl::of::<ListsRetyped>(), "cell.area", why);
}

#[test]
fn a_producer_whose_output_only_encodes_like_its_declarations_is_refused() {
    assert_eq!(<Arc<str>>::FINGERPRINT, String::FINGERPRINT);
    assert_eq!(
        EntityRef::<Shadow>::FINGERPRINT,
        EntityRef::<Body>::FINGERPRINT
    );
    let why = "not its declaration's";
    refused_for(ProgramDecl::of::<ListsSharedText>(), "cell.area", why);
    refused_for(ProgramDecl::of::<ListsShadowRow>(), "cell.area", why);
}

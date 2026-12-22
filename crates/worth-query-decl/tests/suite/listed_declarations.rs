//! What a program lists is what it installs: `Declares` is proven for each
//! listed declaration, and a list naming anything else is refused before a
//! home opens on it.

use worth_query_decl::{
    worth_program, BranchAuthorization, ChangedKey, Declares, Effect, EffectDecl, Entity, Error,
    Evaluation, Listing, Producer, ProducerDecl, ProgramDecl, ProgramParts, RebacPolicy, Rule,
    Scope, ScopeRows, Violation, WorthEntity, WorthInvariant, WorthProducer, WorthProgram,
    WorthSchema,
};

#[derive(WorthSchema)]
#[worth(entity = "cell.body")]
pub struct Body {
    pub volume: i64,
}

macro_rules! rules {
    ($($vis:vis $rule:ident on $entity:ident as $name:literal;)*) => {$(
        $vis struct $rule;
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

/// Listed like any other, though no other crate can name them.
mod private {
    use super::*;

    #[derive(WorthSchema)]
    #[worth(entity = "cell.draft")]
    pub struct Draft {
        pub volume: i64,
    }
    rules! {
        pub Drafted on Draft as "cell.drafted";
    }
}
use private::{Draft, Drafted};

pub struct Exported;

/// Producers handing over one declaration under names and outputs of their
/// own.
macro_rules! producers {
    ($($producer:ident named $name:literal of $output:ty;)*) => {$(
        pub struct $producer;
        impl WorthProducer for $producer {
            const NAME: &'static str = $name;
            type Output = $output;
            const PRODUCER: ProducerDecl =
                ProducerDecl::new::<i64>("cell.area", 1, Evaluation::Fresh).reads(&["cell.body"]);
        }
    )*};
}
producers! {
    Area named "cell.area" of i64;
    Renamed named "cell.mass" of i64;
    Retyped named "cell.area" of bool;
}

worth_program! {
    pub struct Cells;
    name: "cells",
    entities: [Body, Draft],
    producers: [Area],
    rules: [Closed, Drafted],
    effects: [Exported],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

macro_rules! hand_written {
    ($($program:ident: $parts:expr, $declared:ty;)*) => {$(
        struct $program;
        impl WorthProgram for $program {
            const NAME: &'static str = "cells";
            const VERSION: u16 = 1;
            const PARTS: ProgramParts = $parts;
            type Declared = $declared;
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
            entities: [Body],
            producers: [$producer],
            authorization: BranchAuthorization::all_from(RebacPolicy::new()),
        }
    )*};
}
producing! {
    ListsRenamed: Renamed;
    ListsRetyped: Retyped;
}

type Blank = Row<(), ()>;
type Row<A, B> = (A, B, (), (), (), (), (), (), (), (), (), (), (), (), (), ());
type Listings<A, B> = Row<Row<Row<A, B>, Blank>, Blank>;

const BODY: ProgramParts = ProgramParts::new().entities(&[Body::ENTITY]);

hand_written! {
    Empty: ProgramParts::new(), <Cells as WorthProgram>::Declared;
    RuleLeftOut: BODY, Listings<Listing<Entity, Body>, Listing<Rule, Closed>>;
    RuleReplaced: BODY.rules(&[worth_query_decl::RuleDecl::of::<Unchecked>()]),
        Listings<Listing<Entity, Body>, Listing<Rule, Closed>>;
    EffectLeftOut: BODY, Listings<Listing<Entity, Body>, Listing<Effect, Exported>>;
    EffectReplaced: BODY.effects(&[EffectDecl::of::<Closed>()]),
        Listings<Listing<Entity, Body>, Listing<Effect, Exported>>;
    EffectInstalled: BODY.effects(&[EffectDecl::of::<Exported>()]),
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
fn a_producer_whose_name_or_output_is_not_its_declarations_is_refused() {
    let why = "not its declaration's";
    refused_for(ProgramDecl::of::<ListsRenamed>(), "cell.mass", why);
    refused_for(ProgramDecl::of::<ListsRetyped>(), "cell.area", why);
}

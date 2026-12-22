//! What a program lists is what it installs: `Declares` is proven for each
//! listed declaration, and a list naming anything else is refused before a
//! home opens on it.

use worth_query_decl::{
    worth_program, BranchAuthorization, ChangedKey, Declares, Effect, Entity, Error, Listing,
    ProgramDecl, ProgramParts, RebacPolicy, Rule, Scope, ScopeRows, Violation, WorthEntity,
    WorthInvariant, WorthProgram, WorthSchema,
};

#[derive(WorthSchema)]
#[worth(entity = "cell.body")]
pub struct Body {
    pub volume: i64,
}

#[derive(WorthSchema)]
#[worth(entity = "cell.draft")]
struct Draft {
    pub(crate) volume: i64,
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
    Drafted on Draft as "cell.drafted";
}

pub struct Exported;

worth_program! {
    pub struct Cells;
    name: "cells",
    entities: [Body, priv Draft],
    rules: [Closed, priv Drafted],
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

type Blank = Row<(), ()>;
type Row<A, B> = (A, B, (), (), (), (), (), (), (), (), (), (), (), (), (), ());
type Listings<A, B> = Row<Row<Row<A, B>, Blank>, Blank>;

const BODY: ProgramParts = ProgramParts::new().entities(&[Body::ENTITY]);

hand_written! {
    Empty: ProgramParts::new(), <Cells as WorthProgram>::Declared;
    RuleLeftOut: BODY, Listings<Listing<Entity, Body>, Listing<Rule, Closed>>;
    RuleReplaced: BODY.rules(&[worth_query_decl::RuleDecl::of::<Unchecked>()]),
        Listings<Listing<Entity, Body>, Listing<Rule, Closed>>;
    ListedTwice: BODY, Listings<Listing<Entity, Body>, Listing<Entity, Body>>;
}

#[test]
fn a_listed_declaration_is_proven_and_installed_named_or_not() {
    fn proven<P>() -> Result<ProgramDecl, Error>
    where
        P: WorthProgram + Declares<Entity, Body> + Declares<Entity, Draft>,
        P: Declares<Rule, Closed> + Declares<Rule, Drafted> + Declares<Effect, Exported>,
    {
        ProgramDecl::of::<P>()
    }
    let program = proven::<Cells>().unwrap();
    let rules = program.parts().rules.iter().map(|rule| rule.name());
    assert_eq!(rules.collect::<Vec<_>>(), ["cell.closed", "cell.drafted"]);
    assert!(program.schema("cell.draft").is_some());
}

#[test]
fn a_program_listing_what_its_parts_leave_out_is_refused() {
    let refused = |program: Result<ProgramDecl, Error>, name: &str| match program {
        Err(Error::InvalidDeclaration { item, reason }) => {
            assert_eq!(item, name);
            assert!(reason.contains("does not install"), "{reason}");
        }
        other => panic!("{other:?}"),
    };
    refused(ProgramDecl::of::<Empty>(), "cell.body");
    refused(ProgramDecl::of::<RuleLeftOut>(), "cell.closed");
    // A rule of the same name that checks nothing does not stand in.
    refused(ProgramDecl::of::<RuleReplaced>(), "cell.closed");
}

#[test]
fn a_program_listing_one_declaration_for_two_types_is_refused() {
    assert!(matches!(
        ProgramDecl::of::<ListedTwice>(),
        Err(Error::DuplicateName { name }) if name == "cell.body"
    ));
}

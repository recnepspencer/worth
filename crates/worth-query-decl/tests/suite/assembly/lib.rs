//! A separate domain can use Model without knowing the final program.
#![forbid(unsafe_code)]
use part_model::{Body, Model};
use worth_query_decl::lowering::{ChangedKey, Declares, Entity, WorthInvariant};
use worth_query_decl::{worth_part, Scope, ScopeRows, Violation, WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "cad.seat")]
pub struct Seat {
    pub depth: i64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "cad.fits", from = Seat, to = Body)]
pub struct Fits {}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "cad.clearance", question = worth_query_decl::EntityRef<Seat>, output = i64, reads(Seat::DEPTH, Body::VOLUME))]
pub struct Clearance;

pub struct Positive;
impl ::worth_query_decl::__macro::WorthDeclaration for Positive {
    type Kind = ::worth_query_decl::lowering::Rule;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Rule(
            ::worth_query_decl::lowering::RuleDecl::of::<Self>(),
        );
}
impl WorthInvariant for Positive {
    const NAME: &'static str = "cad.positive";
    type Entity = Seat;
    fn prepare_scope(_: ChangedKey<'_, Seat>) -> Scope<Seat> {
        Scope::table()
    }
    fn check(_: &Scope<Seat>, _: ScopeRows<'_, Seat>) -> Result<(), Violation> {
        Ok(())
    }
}

worth_part! {
    pub struct Assembly;
    uses: [Model],
    declare: [Positive, Seat, Clearance, Fits],
}

const _: () = {
    const fn needs_body<P: Declares<Entity, Body>>() {}
    needs_body::<Assembly>();
};

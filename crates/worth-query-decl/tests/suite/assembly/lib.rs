//! A separate domain can use Model without knowing the final program.
#![forbid(unsafe_code)]
use part_model::{Body, Model};
use worth_query_decl::{
    worth_part, ChangedKey, Declares, Entity, Scope, ScopeRows, Violation, WorthInvariant,
    WorthProducer, WorthSchema,
};

#[derive(WorthSchema)]
#[worth(entity = "cad.seat")]
pub struct Seat {
    pub depth: i64,
}

#[derive(WorthSchema)]
#[worth(relation = "cad.fits", from = Seat, to = Body)]
pub struct Fits {}

#[derive(WorthProducer)]
#[worth(producer = "cad.clearance", evaluation = fresh, output = i64, reads(Seat::DEPTH, Body::VOLUME))]
pub struct Clearance;

pub struct Positive;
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
    entities: [Seat],
    relations: [Fits],
    producers: [Clearance],
    rules: [Positive],
}

const _: () = {
    const fn needs_body<P: Declares<Entity, Body>>() {}
    needs_body::<Assembly>();
};

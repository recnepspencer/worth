//! The model owns body dimensions, pricing and the diameter calculation.
#![forbid(unsafe_code)]

use worth_query_decl::{
    worth_part, ChangedKey, EntityRef, Scope, ScopeRows, Value, Violation, WorthInvariant,
    WorthManagedIndex, WorthProducer, WorthSchema,
};
use worth_query_host::{Error, IndexProbe, PartBuilder, PinnedSnapshot, ProducerReads, Unproduced};

#[derive(WorthSchema)]
#[worth(entity = "cad.body")]
pub struct Body {
    pub radius: i64,
    #[worth(sensitive)]
    pub cost: i64,
}

#[derive(WorthManagedIndex)]
#[worth(index = "cad.by_radius", on = Body, ordered(radius))]
pub struct ByRadius;

pub struct PositiveRadius;

impl WorthInvariant for PositiveRadius {
    const NAME: &'static str = "cad.positive_radius";
    type Entity = Body;

    fn prepare_scope(key: ChangedKey<'_, Body>) -> Scope<Body> {
        Scope::row(key.entity())
    }

    fn check(_: &Scope<Body>, rows: ScopeRows<'_, Body>) -> Result<(), Violation> {
        for row in rows.iter() {
            if row.get(Body::RADIUS)? <= 0 {
                return Err(Violation::new("radius must be positive").witness(Body::RADIUS));
            }
        }
        Ok(())
    }
}

#[derive(WorthProducer)]
#[worth(producer = "cad.diameter", evaluation = fresh, output = i64, reads(Body), required)]
pub struct Diameter;

worth_part! {
    pub struct ModelPart;
    entities: [Body],
    indexes: [ByRadius],
    rules: [PositiveRadius],
    producers: [Diameter],
}

pub fn diameter(
    reads: &mut ProducerReads<'_, '_, '_>,
    body: EntityRef<Body>,
) -> Result<i64, Unproduced> {
    reads
        .field(body, Body::RADIUS)?
        .checked_mul(2)
        .ok_or_else(|| Unproduced::refused("diameter overflow"))
}

pub fn install_model(builder: PartBuilder<ModelPart>) -> PartBuilder<ModelPart> {
    builder.produce::<Diameter, Body>(diameter)
}

pub struct ModelRead {
    at: PinnedSnapshot<ModelPart>,
}

impl ModelRead {
    pub fn new(at: PinnedSnapshot<ModelPart>) -> Self {
        Self { at }
    }

    pub fn body(&self, id: EntityRef<Body>) -> Result<BodyView, Error> {
        self.at.view(id)
    }

    pub fn diameter(&self, id: EntityRef<Body>) -> Result<Option<i64>, Error> {
        self.at.produced::<Diameter, _>(id)
    }

    pub fn by_radius(&self, radius: i64) -> Result<Vec<EntityRef<Body>>, Error> {
        self.at
            .probe::<ByRadius>(&IndexProbe::Successor {
                key: vec![Value::Int(radius)],
                inclusive: true,
                upper: Some(vec![Value::Int(radius)]),
            })?
            .iter()
            .map(|row| row.id())
            .collect()
    }
}

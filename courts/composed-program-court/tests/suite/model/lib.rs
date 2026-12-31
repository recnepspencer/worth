//! The model owns body dimensions, pricing and the diameter calculation.
#![forbid(unsafe_code)]

use worth_query_decl::{
    worth_part, ChangedKey, EntityRef, IndexProbe, ProducerRefusal, Scope, ScopeRows, Value,
    Violation, WorthEntity, WorthInvariant, WorthManagedIndex, WorthProducer,
};
use worth_query_host::{Error, PinnedSnapshot, SnapshotRead};
use worth_query_open::{PartBuilder, ProducerReads, Unproduced};

#[derive(WorthEntity)]
#[worth(name = "cad.body")]
pub struct Body {
    pub radius: i64,
    #[worth(sensitive)]
    pub cost: i64,
}

#[derive(WorthManagedIndex)]
#[worth(name = "cad.by_radius", on = Body, ordered(radius))]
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

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "cad.diameter_refusal")]
pub enum DiameterRefusal {
    #[worth(say = "a radius of {radius} has no diameter")]
    Overflow { radius: i64 },
}

#[derive(WorthProducer)]
#[worth(name = "cad.diameter", refusal = DiameterRefusal, subject = Body, output = i64, reads(Body::RADIUS))]
pub struct Diameter;

worth_part! {
    pub struct ModelPart;
    entities: [Body],
    indexes: [ByRadius],
    rules: [PositiveRadius],
    producers: [Diameter],
}

pub fn diameter(
    reads: &mut ProducerReads<'_, Diameter>,
    body: EntityRef<Body>,
) -> Result<i64, Unproduced<DiameterRefusal>> {
    let radius = reads.read_field(body, Body::RADIUS)?;
    let diameter = radius.checked_mul(2);
    Ok(diameter.ok_or(DiameterRefusal::Overflow { radius })?)
}

pub fn install_model(builder: PartBuilder<ModelPart>) -> PartBuilder<ModelPart> {
    builder.bind_producer::<Diameter>(diameter)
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
        self.at.output::<Diameter>(id)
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

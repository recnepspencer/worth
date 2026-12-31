//! The assembly uses the model's settled diameter and its disclosed body view.
#![forbid(unsafe_code)]

use cad_model::{Body, Diameter, ModelPart, ModelRead};
use worth_query_decl::lowering::Disclosed;
use worth_query_decl::{worth_part, EntityRef, ProducerRefusal, WorthEntity, WorthProducer};
use worth_query_host::{Error, ExecutionBudget, PinnedSnapshot, SnapshotRead};
use worth_query_open::{PartBuilder, ProducerReads, Unproduced};
use worth_query_ops::{CancellationSource, PinnedSnapshotOpsExt};

#[derive(WorthEntity)]
#[worth(name = "cad.seat", disclosed_with = Body)]
pub struct Seat {
    pub body: EntityRef<Body>,
    pub bore: i64,
}

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "cad.clearance_refusal")]
pub enum ClearanceRefusal {
    #[worth(say = "the body has no diameter")]
    MissingDiameter,
    #[worth(say = "a bore of {bore} has no clearance around {diameter}")]
    Overflow { bore: i64, diameter: i64 },
}

#[derive(WorthProducer)]
#[worth(name = "cad.clearance", refusal = ClearanceRefusal, subject = Seat, output = i64, uses(Diameter), reads(Seat::{BODY, BORE}))]
pub struct Clearance;

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "cad.quote", question = EntityRef<Body>, output = Vec<u8>, reads(Body::COST), memo = none)]
pub struct Quote;

worth_part! {
    pub struct AssemblyPart;
    uses: [ModelPart],
    declare: [Seat, Clearance, Quote],
}

pub fn clearance(
    reads: &mut ProducerReads<'_, Clearance>,
    seat: EntityRef<Seat>,
) -> Result<i64, Unproduced<ClearanceRefusal>> {
    let body = reads.read_field(seat, Seat::BODY)?;
    let diameter = reads
        .output::<Diameter>(body)?
        .ok_or(ClearanceRefusal::MissingDiameter)?;
    let bore = reads.read_field(seat, Seat::BORE)?;
    let clearance = bore.checked_sub(diameter);
    Ok(clearance.ok_or(ClearanceRefusal::Overflow { bore, diameter })?)
}

pub fn install_assembly(builder: PartBuilder<AssemblyPart>) -> PartBuilder<AssemblyPart> {
    builder
        .bind_producer::<Clearance>(clearance)
        .bind_recipe::<Quote>(|reads, &id| {
            let model = reads.part::<ModelPart>();
            Ok(quote_bytes(
                reads.view(id)?.radius,
                model.field(id, Body::COST)?,
            ))
        })
}

pub struct AssemblyRead {
    at: PinnedSnapshot<AssemblyPart>,
}

impl AssemblyRead {
    pub fn new(at: PinnedSnapshot<AssemblyPart>) -> Self {
        Self { at }
    }

    pub fn model(&self) -> ModelRead {
        ModelRead::new(self.at.program_part::<ModelPart>())
    }

    pub fn seat(&self, id: EntityRef<Seat>) -> Result<SeatView, Error> {
        self.at.view(id)
    }

    pub fn clearance(&self, id: EntityRef<Seat>) -> Result<Option<i64>, Error> {
        self.at.output::<Clearance>(id)
    }

    pub fn quote(&self, id: EntityRef<Body>) -> Result<Vec<u8>, Error> {
        let body = self.at.view(id)?;
        Ok(quote_bytes(body.radius, body.cost))
    }

    pub fn memoized_quote(&self, id: EntityRef<Body>) -> Result<Vec<u8>, Error> {
        let all = std::num::NonZeroU64::MAX;
        let stop = CancellationSource::new().token();
        let job = self
            .at
            .compute_job(ExecutionBudget::bounded(all, all), stop)?;
        let (quote, _) = job.run(|job| job.ask::<Quote>(&id))?;
        let worth_query_decl::Answer::Answered(bytes) = quote;
        Ok(bytes)
    }
}

pub fn quote_bytes(radius: i64, cost: Disclosed<i64>) -> Vec<u8> {
    match cost {
        Disclosed::Present(value) => format!("radius={radius},cost={value}"),
        Disclosed::Absent => format!("radius={radius},cost=absent"),
        Disclosed::Withheld => format!("radius={radius},cost=withheld"),
    }
    .into_bytes()
}

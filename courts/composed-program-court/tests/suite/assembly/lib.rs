//! The assembly uses the model's settled diameter and its disclosed body view.
#![forbid(unsafe_code)]

use cad_model::{Body, Diameter, ModelPart, ModelRead};
use worth_query_decl::{worth_part, EntityRef, WorthProducer, WorthSchema};
use worth_query_host::{
    CancellationSource, Disclosed, Error, ExecutionBudget, PartBuilder, PinnedSnapshot,
    ProducerReads, Reading, Unproduced,
};

#[derive(WorthSchema)]
#[worth(entity = "cad.seat", disclosed_with = Body)]
pub struct Seat {
    pub body: EntityRef<Body>,
    pub bore: i64,
}

#[derive(WorthProducer)]
#[worth(producer = "cad.clearance", subject = Seat, output = i64, uses(Diameter), reads(Seat::{BODY, BORE}))]
pub struct Clearance;

#[derive(WorthProducer)]
#[worth(producer = "cad.quote", evaluation = fresh, output = Vec<u8>, reads(Body::COST))]
pub struct Quote;

worth_part! {
    pub struct AssemblyPart;
    uses: [ModelPart],
    entities: [Seat],
    producers: [Clearance, Quote],
}

pub fn clearance(
    reads: &mut ProducerReads<'_, Clearance>,
    seat: EntityRef<Seat>,
) -> Result<i64, Unproduced> {
    let body = reads.field(seat, Seat::BODY)?;
    let diameter = reads
        .output::<Diameter>(body)?
        .ok_or_else(|| Unproduced::refused("missing diameter"))?;
    reads
        .field(seat, Seat::BORE)?
        .checked_sub(diameter)
        .ok_or_else(|| Unproduced::refused("clearance overflow"))
}

pub fn install_assembly(builder: PartBuilder<AssemblyPart>) -> PartBuilder<AssemblyPart> {
    builder.produce::<Clearance>(clearance)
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
        self.at.produced::<Clearance>(id)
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
        let rows = [id.id()];
        let (quote, _) = job.run(|job| {
            let reading = Reading::for_rows(b"quote", &rows);
            Ok(job.produce::<Quote>(reading, |reads, _| {
                let model = reads.part::<ModelPart>();
                Ok(quote_bytes(
                    reads.view(id)?.radius,
                    model.field(id, Body::COST)?,
                ))
            })?)
        })?;
        Ok(quote)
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

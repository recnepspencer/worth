use worth_query_decl::{EntityRef, WorthEntity};
use worth_query_decl::lowering::{WorthEntity};
use worth_query_host::{ProducerReads, ProducerStop};

#[derive(WorthEntity)]
#[worth(name = "fence.panel")]
pub struct Panel {
    pub width: i64,
}

#[derive(WorthEntity)]
#[worth(name = "fence.rate_card")]
pub struct RateCard {
    pub rate: i64,
}

#[derive(worth_query_decl::WorthReads)] #[worth(reads(Panel::WIDTH))] pub struct Measure;
/// The lawful twin: a field of the row's own entity.
fn width(reads: &mut ProducerReads<'_, Measure>, id: EntityRef<Panel>) -> Result<i64, ProducerStop> {
    reads.read_field(id, Panel::WIDTH)
}

/// A panel read through a rate card's field: the handle names the entity.
fn rate(reads: &mut ProducerReads<'_, Measure>, id: EntityRef<Panel>) -> Result<i64, ProducerStop> {
    reads.read_field(id, RateCard::RATE)
}

fn main() {}

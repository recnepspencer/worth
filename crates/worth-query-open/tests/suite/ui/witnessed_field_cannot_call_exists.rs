use worth_query_decl::*;
use worth_query_decl::lowering::*;
use worth_query_open::ProducerReads;

#[derive(WorthEntity)]
#[worth(name = "floor.block")]
pub struct Block {
    pub area: SpatialBox<3>,
    pub cost: i64,
}

#[derive(WorthIndex)]
#[worth(name = "floor.areas", on = Block, spatial(area))]
pub struct Areas;

#[derive(WorthSettledRow)]
#[worth(name = "floor.near", key(left, right), witnessed_by(left, right))]
pub struct Near {
    pub left: EntityRef<Block>,
    pub right: EntityRef<Block>,
    pub distance: i64,
    #[worth(sensitive)]
    pub price: Detailed<i64, NoRefusal>,
}

#[worth_query_decl::settle_inputs(reads(Block::COST))]
pub struct Price;

#[derive(WorthPairProducer)]
#[worth(name = "floor.find", left = Areas, right = Areas, row = Near,
        reads(Block::AREA), detail = Price)]
pub struct Find;

fn wrong(
    pair: &mut ProducerReads<'_, Find>,
    detail: &mut ProducerReads<'_, <Find as WorthPairProducer>::Detail>,
    block: EntityRef<Block>,
) {
    let _ = pair.exists(block);
    let _ = detail.exists(block);
}

#[derive(WorthEntity)]
#[worth(name = "floor.step")]
pub struct Step {
    #[worth(weak_ref = "membership")]
    pub parent: EntityRef<Block>,
    pub offset: i64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "floor.inner", from = Step, to = Block, max_out = 1)]
pub struct Inner {}

#[derive(WorthIndex)]
#[worth(name = "floor.steps", on = Step, ordered(parent))]
pub struct Steps;

#[derive(WorthSettledRow)]
#[worth(name = "floor.placed", key(root), witnessed_by(path))]
pub struct Placed {
    pub root: EntityRef<Step>,
    pub offset: i64,
}

#[derive(WorthPathProducer)]
#[worth(name = "floor.place", root = Step, start = Step::PARENT, steps = Steps,
        inward = Inner, row = Placed, max_depth = 4, reads(Step::OFFSET))]
pub struct Place;

fn wrong_path(path: &mut ProducerReads<'_, Place>, step: EntityRef<Step>) {
    let _ = path.exists(step);
}

fn main() {}

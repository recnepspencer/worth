use worth_query_decl::{EntityRef, EvidenceRef, WorthProducer, WorthSchema};

#[derive(WorthSchema)]
#[worth(entity = "bank.lot")]
pub struct Lot { pub size: u64 }

#[derive(WorthSchema)]
#[worth(entity = "bank.tax")]
pub struct Tax { pub rate: u64 }

#[derive(WorthProducer)]
#[worth(producer = "bank.price", evaluation = fresh, question = EntityRef<Lot>, output = u64, reads(Tax::RATE))]
pub struct Price;

#[derive(WorthSchema)]
#[worth(entity = "bank.appraisal", answers = Price)]
pub struct Appraisal {
    pub lot: EntityRef<Lot>,
    #[worth(evidence)] pub asked: EvidenceRef<Price>,
    #[worth(answer)] pub amount: Option<u64>,
}

#[derive(WorthProducer)]
#[worth(producer = "bank.live", evaluation = fresh, question = EntityRef<Lot>, output = u64, reads(Lot::SIZE), require_fresh_occurrence)]
pub struct Live;

#[derive(WorthSchema)]
#[worth(entity = "bank.unsealed", answers = Live)]
pub struct Unsealed {
    pub lot: EntityRef<Lot>,
    #[worth(evidence)] pub asked: EvidenceRef<Live>,
    #[worth(answer)] pub amount: Option<u64>,
}

#[derive(WorthSchema)]
#[worth(entity = "bank.swapped", answers = Price)]
pub struct Swapped {
    pub tax: EntityRef<Tax>,
    #[worth(evidence)] pub asked: EvidenceRef<Live>,
    #[worth(answer)] pub amount: Option<u64>,
}

fn main() {}

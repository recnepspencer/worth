use worth_query_decl::{EntityRef, EvidenceRef, WorthEntity};
use worth_query_decl::lowering::{WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "bank.lot")]
pub struct Lot { pub size: u64 }

#[derive(WorthEntity)]
#[worth(name = "bank.tax")]
pub struct Tax { pub rate: u64 }

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "bank.price", question = EntityRef<Lot>, output = u64, reads(Tax::RATE))]
pub struct Price;

#[derive(WorthEntity)]
#[worth(name = "bank.appraisal", answers = Price)]
pub struct Appraisal {
    pub lot: EntityRef<Lot>,
    #[worth(evidence)] pub asked: EvidenceRef<Price>,
    #[worth(answer)] pub amount: Option<u64>,
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "bank.live", question = EntityRef<Lot>, output = u64, reads(Lot::SIZE), require_fresh_occurrence)]
pub struct Live;

#[derive(WorthEntity)]
#[worth(name = "bank.unsealed", answers = Live)]
pub struct Unsealed {
    pub lot: EntityRef<Lot>,
    #[worth(evidence)] pub asked: EvidenceRef<Live>,
    #[worth(answer)] pub amount: Option<u64>,
}

#[derive(WorthEntity)]
#[worth(name = "bank.swapped", answers = Price)]
pub struct Swapped {
    pub tax: EntityRef<Tax>,
    #[worth(evidence)] pub asked: EvidenceRef<Live>,
    #[worth(answer)] pub amount: Option<u64>,
}

fn main() {}

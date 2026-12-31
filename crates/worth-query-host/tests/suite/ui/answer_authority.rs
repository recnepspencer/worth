use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, EvidenceRef, FieldRef, RebacPolicy, WorthAction,
    WorthProducer, WorthSchema,
};
use worth_query_host::{CurrentAnswer, Draft, Error, Standing};

#[derive(WorthSchema)]
#[worth(entity = "bank.lot")]
pub struct Lot { pub size: u64 }

#[derive(WorthProducer)]
#[worth(producer = "bank.price", evaluation = fresh, question = EntityRef<Lot>, output = u64, reads(Lot::SIZE))]
pub struct Price;

#[derive(WorthSchema)]
#[worth(entity = "bank.appraisal", answers = Price)]
pub struct Appraisal {
    pub lot: EntityRef<Lot>,
    #[worth(evidence)] pub asked: EvidenceRef<Price>,
    #[worth(answer)] pub amount: Option<u64>,
}

#[derive(WorthAction)]
#[worth(action = "bank.edit", writes(Appraisal, Lot))]
pub struct Edit {}

worth_program! {
    pub struct Bank;
    name: "bank", entities: [Lot, Appraisal], actions: [Edit], producers: [Price],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn forge(d: &mut Draft<'_, Bank, Edit>, row: EntityRef<Appraisal>, lot: EntityRef<Lot>) -> Result<(), Error> {
    let _ = EvidenceRef::<Price>::new();
    d.set(row, Appraisal::AMOUNT, Some(9))?;
    d.set(row, FieldRef::<Appraisal, [u8; 32], 1>::new(1), [0; 32])?;
    d.request_answer::<Lot>(lot)?;
    Ok(())
}

fn unchecked(s: Standing<'_, Appraisal>) -> CurrentAnswer<'_, Appraisal> {
    match s {
        Standing::Current(price) => price,
    }
}

fn main() {}

use worth_query_decl::lowering::CheckVerdict;
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, ProducerRefusal, RebacPolicy, Verdict,
    WorthAction, WorthEntity, WorthGroup, WorthProducer,
};
use worth_query_host::SnapshotRead;
use worth_query_host::{ChargedBytes, Error, PinnedSnapshot};
use worth_query_open::{HomeBuilder, ProducerStop};

#[derive(WorthEntity)]
#[worth(name = "bins.bin")]
pub struct Bin {
    pub counted: i64,
}

#[derive(WorthEntity)]
#[worth(name = "bins.carton", disclosed_with = Bin, via = bin)]
pub struct Carton {
    pub bin: EntityRef<Bin>,
    pub lot: i64,
}

#[derive(WorthGroup)]
#[worth(name = "bins.lots", groups(Carton by (Carton::LOT)))]
pub struct Lots;

#[derive(WorthGroup)]
#[worth(name = "bins.other_lots", groups(Carton by (Carton::LOT)))]
pub struct OtherLots;

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "bins.count_reason")]
pub enum CountReason {
    #[worth(say = "short by {by}")]
    Short { by: i64 },
}

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "bins.weight_reason")]
pub enum WeightReason {
    #[worth(say = "not weighed")]
    NotWeighed,
}

#[derive(WorthProducer)]
#[worth(name = "bins.check_count", subject = Bin, check(pass = i64, fail = CountReason), reads(Bin::COUNTED))]
pub struct CheckCount;

#[derive(WorthProducer)]
#[worth(name = "bins.check_lot", subject = Lots, check(pass = i64, fail = CountReason))]
pub struct CheckLot;

#[derive(WorthProducer)]
#[worth(name = "bins.weight", subject = Bin, output = i64, refusal = WeightReason)]
pub struct Weight;

#[derive(WorthAction)]
#[worth(name = "bins.edit", writes(Bin, Carton))]
pub struct Edit {}

worth_program! {
    pub struct Bins;
    name: "bins.bins",


    declare: [Bin, Carton, CheckCount, CheckLot, Weight, Edit],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// Each refusal fixture gets one of these wrong.
pub fn lawful(
    builder: HomeBuilder<Bins>,
    pin: &PinnedSnapshot<Bins>,
    bin: EntityRef<Bin>,
) -> Result<[CheckVerdict; 2], Error> {
    let _ = builder
        .bind_producer::<CheckCount>(|reads, bin| match reads.read_field(bin, Bin::COUNTED)? {
            counted if counted < 0 => Err(CountReason::Short { by: -counted }.into()),
            counted => Ok(Verdict::Proved(counted)),
        })
        .bind_producer::<Weight>(|reads, _| {
            let charged = reads.with_work(|_, work| Ok(work.charge(1, ChargedBytes::ZERO)?));
            let stop: ProducerStop = charged.err().ok_or(WeightReason::NotWeighed)?;
            Err(stop.into())
        });
    let _ = pin.output::<Weight>(bin)?;
    Ok([
        pin.check::<CheckCount>(bin)?,
        pin.check::<CheckLot>(&worth_query_decl::lowering::GroupRef::<Lots>::new(
            bin,
            (7,),
        ))?,
    ])
}

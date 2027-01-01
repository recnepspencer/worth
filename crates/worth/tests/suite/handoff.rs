use std::sync::{mpsc, Arc};
use worth::open::*;
use worth::prelude::*;
use worth::worker::{
    HomeWorkerBuilder, HybridSigningKey, JobAuthority, JobDispatch, JobDispatcher, JobHost, JobRun,
    MasterKey, SecretBinding,
};

const SYNC: PurposeId = PurposeId::new(51);

#[entity(name = "shop.order", edits(insert, set(number)))]
pub struct Order {
    pub number: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "shop.number")]
pub struct OrderNumber {
    pub number: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "shop.reply")]
pub struct Reply {
    pub number: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "shop.reject")]
pub enum Reject {
    #[worth(say = "order mismatch")]
    WrongOrder,
}

#[question(name = "shop.handoff", about = Order,
    answered_by = worker(row = Sync, name = "shop.sync", field = order,
        value = Reply, job = SendOrder, destination = 71, operation = 1, purpose = SYNC),
    lease = "60s", attempts = 3)]
pub fn handoff(
    r: &Reads<'_, Shop, Handoff>,
    id: &EntityRef<Order>,
) -> Result<OrderNumber, Demanded<Reject>> {
    Ok(OrderNumber {
        number: r.at(*id).number().map_err(Error::from)?,
    })
}

#[admit(for = Sync)]
pub fn admit_ack(
    asked: &OrderNumber,
    ack: &Reply,
    _: &UploadedParts<'_, Sync>,
    _: &Work,
) -> Result<(), AnswerRejection<Reject>> {
    if asked.number != ack.number {
        return Err(AnswerRejection::refused(Reject::WrongOrder));
    }
    Ok(())
}

#[action(name = "shop.send", subject = order, writes(Handoff))]
pub fn send(
    d: &mut Draft<'_, Shop, Send>,
    order: EntityRef<Order>,
    agent: Principal,
) -> Result<(), Error> {
    d.ask::<Handoff>((order, JobAuthority::Workload(agent.into())))?;
    Ok(())
}

#[read(program = Shop, name = "shop.answer")]
pub fn received(r: &Reads, order: EntityRef<Order>) -> Answer<Option<Reply>> {
    r.at(order).current::<Sync>()
}

#[part(
    entities(Order, Sync),
    questions(Handoff, AdmitAck, Received),
    actions(Send)
)]
impl Orders {}

program! {
    pub struct Shop;
    name: "shop",
    resources: [JobDispatcher<Shop>],
    parts: [Orders],
    records: [JobRun],
    effects: [JobDispatch<SendOrder>],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[role(
    name = "shop.buyer",
    main(Enter, Commit, Read, Write),
    Order(Read, Write)
)]
pub struct Buyer;

#[role(name = "shop.agent", main(Enter, Commit, Read, Write))]
pub struct Agent;

#[test]
fn a_reply_goes_stale_when_its_input_changes() -> Result<(), Box<dyn std::error::Error>> {
    let id = HomeId::from_bytes([1; 16]);
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1)));
    let config = HomeConfig::new(id, clock, CursorKey::new([7; 32]));
    let (home, _) = HomeBuilder::<Shop>::new(RamMedia::new(&RamDisk::new()), config)
        .provide_from(JobDispatcher::open)
        .open()?;
    let s = home.session(home.enroll("buyer", Buyer)?)?;
    let order = s.act(Order::insert(NewOrder { number: 7 }))?;
    let bot = home.enroll("sync", Agent)?;
    let grant = Grant::allow(
        grant_named(b"sync.order"),
        bot,
        Rights::of(&[Ability::Read, Ability::Write]),
        GrantTarget::Entity(order.id()),
    );
    home.govern(|tx| tx.grant(&grant.for_purpose(SYNC)))?;
    let kms = LocalKmsProvider::from_master_key(MasterKey::hybrid([3; 32]));
    let (key, _sealed) = HybridSigningKey::create(
        &kms,
        SecretBinding {
            home: id,
            entity: bot,
            aspect: "shop.lease",
            field: "seeds",
            scope: &KmsScope::new("shop.jobs")?,
        },
    )?;
    let jobs = JobHost::open(home.clone(), key)?;
    let (tx, rx) = mpsc::channel();
    let mut worker = jobs
        .serve::<SendOrder>(HomeWorkerBuilder::new(&home), move |frame| {
            tx.send(frame)
                .map_err(|_| worth::worker::Error::InvalidConfig)
        })?
        .build()?;
    s.act(Send {
        order,
        agent: Principal::new(bot)?,
    })?;
    assert_eq!(s.read(Received { order })?, None);
    worker.drain_due()?;
    let frame = rx.try_recv()?;
    assert_eq!(frame.question.number, 7);
    let token = jobs.verify(&frame.lease)?;
    jobs.complete::<SendOrder>(
        token,
        &Reply {
            number: frame.question.number,
        },
    )?;
    assert_eq!(s.read(Received { order })?, Some(Reply { number: 7 }));
    s.act(Order::edit(order).number(8))?;
    assert_eq!(s.read(Received { order })?, None);
    Ok(())
}

use super::*;
use worth_query_decl::WorthProducer;

#[derive(Clone, Copy, Debug, PartialEq, Eq, WorthBinaryValue)]
#[worth(name = "bank.state")]
#[repr(u8)]
pub enum State {
    Open = 1,
    Closed = 2,
}

#[derive(WorthEntity)]
#[worth(name = "bank.statement", frozen_when(STATE = State::Closed))]
pub struct Statement {
    pub state: State,
    pub units: i64,
}

#[derive(WorthEntity)]
#[worth(name = "bank.line", disclosed_with = Statement)]
pub struct Line {
    pub statement: EntityRef<Statement>,
    pub amount: i64,
}

#[derive(WorthEntity)]
#[worth(name = "bank.rate")]
pub struct Rate {
    #[worth(public_projection)]
    pub price: i64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "bank.quote", from = Statement, to = Rate, max_out = 1)]
pub struct Quote;

#[derive(WorthProducer)]
#[worth(name = "bank.convert", subject = Statement, output = i64, linked(Quote, Rate::PRICE), reads(Statement::UNITS))]
pub struct Converted;

#[derive(WorthAction)]
#[worth(name = "bank.post", writes(Statement, Line, Rate, Quote))]
pub struct Post {}

worth_program! {
    pub struct Bank;
    name: "bank",
    entities: [Statement, Line, Rate],
    relations: [Quote],
    actions: [Post],
    producers: [Converted],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn closed_statement_preserves_lines_and_recomputes_at_the_current_rate() {
    let home = worth_query_open::HomeBuilder::<Bank>::new(RamMedia::new(&RamDisk::new()), config())
        .bind_producer::<Converted>(|reads, id| {
            let price = reads
                .linked_field::<Quote, _, _>(id, Rate::PRICE)?
                .unwrap_or_default();
            Ok(price * reads.read_field(id, Statement::UNITS)?)
        })
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "teller", OWNER);
    let s = home.session(who).unwrap();
    let ((statement, line, rate), _) = s
        .act(Run::fresh(who, Post {}), |w, _| {
            let statement = w.insert(Statement {
                state: State::Open,
                units: 3,
            })?;
            let line = w.insert(Line {
                statement,
                amount: 3,
            })?;
            let rate = w.insert(Rate { price: 2 })?;
            w.relate::<Quote>(statement, rate)?;
            Ok((statement, line, rate))
        })
        .and_then(Acted::executed)
        .unwrap();
    s.act(Run::fresh(who, Post {}), |w, _| {
        w.set(statement, Statement::STATE, State::Closed)
    })
    .unwrap();
    let closed = s.pin().unwrap();
    frozen(
        s.act(Run::fresh(who, Post {}), |w, _| {
            w.set(line, Line::AMOUNT, 7)
        }),
        statement.id(),
    );
    s.act(Run::fresh(who, Post {}), |w, _| w.set(rate, Rate::PRICE, 5))
        .unwrap();
    assert_eq!(closed.output::<Converted>(statement).unwrap(), Some(6));
    let latest = s.pin().unwrap();
    assert_eq!(latest.output::<Converted>(statement).unwrap(), Some(15));
    assert_eq!(latest.row(line).unwrap().amount, 3);
}

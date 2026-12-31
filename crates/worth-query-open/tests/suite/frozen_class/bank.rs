use super::*;
use worth_query_decl::{WorthAction, WorthProducer};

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

#[worth_query_host::action(name = "bank.set_line_amount", writes(Line::AMOUNT))]
pub fn set_line_amount(
    d: &mut worth_query_host::Draft<'_, Bank, SetLineAmount>,
    row: worth_query_decl::EntityRef<Line>,
    value: i64,
) -> Result<(), worth_query_host::Error> {
    d.set(row, Line::AMOUNT, value)
}

#[worth_query_host::action(name = "bank.set_rate_price", writes(Rate::PRICE))]
pub fn set_rate_price(
    d: &mut worth_query_host::Draft<'_, Bank, SetRatePrice>,
    row: worth_query_decl::EntityRef<Rate>,
    value: i64,
) -> Result<(), worth_query_host::Error> {
    d.set(row, Rate::PRICE, value)
}

#[worth_query_host::action(
    name = "bank.act_closed_statement_preserves_lines_and_recomputes_at_the_current_rate",
    writes(Statement, Line, Rate, Quote)
)]
pub fn act_closed_statement_preserves_lines_and_recomputes_at_the_current_rate(
    w: &mut worth_query_host::Draft<
        '_,
        Bank,
        ActClosedStatementPreservesLinesAndRecomputesAtTheCurrentRate,
    >,
) -> Result<
    (
        worth_query_decl::EntityRef<Statement>,
        worth_query_decl::EntityRef<Line>,
        worth_query_decl::EntityRef<Rate>,
    ),
    worth_query_host::Error,
> {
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
}

#[worth_query_host::action(
    name = "bank.act_closed_statement_preserves_lines_and_recomputes_at_the_current_rate_2",
    writes(Statement, Line, Rate, Quote)
)]
pub fn act_closed_statement_preserves_lines_and_recomputes_at_the_current_rate_2(
    w: &mut worth_query_host::Draft<
        '_,
        Bank,
        ActClosedStatementPreservesLinesAndRecomputesAtTheCurrentRate2,
    >,
    statement: worth_query_decl::EntityRef<Statement>,
) -> Result<(), worth_query_host::Error> {
    w.set(statement, Statement::STATE, State::Closed)
}

worth_program! {
    pub struct Bank;
    name: "bank",




    declare: [Statement, Line, Rate, Converted, Post, Quote, SetLineAmount, SetRatePrice, ActClosedStatementPreservesLinesAndRecomputesAtTheCurrentRate, ActClosedStatementPreservesLinesAndRecomputesAtTheCurrentRate2],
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
        .act(Run::fresh(
            ActClosedStatementPreservesLinesAndRecomputesAtTheCurrentRate {},
        ))
        .and_then(Acted::executed)
        .unwrap();
    s.act(Run::fresh(
        ActClosedStatementPreservesLinesAndRecomputesAtTheCurrentRate2 { statement },
    ))
    .unwrap();
    let closed = s.pin().unwrap();
    frozen(
        s.act(Run::fresh(SetLineAmount {
            row: line,
            value: 7,
        })),
        statement.id(),
    );
    s.act(Run::fresh(SetRatePrice {
        row: rate,
        value: 5,
    }))
    .unwrap();
    assert_eq!(closed.output::<Converted>(statement).unwrap(), Some(6));
    let latest = s.pin().unwrap();
    assert_eq!(latest.output::<Converted>(statement).unwrap(), Some(15));
    assert_eq!(latest.row(line).unwrap().amount, 3);
}

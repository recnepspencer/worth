use super::*;

/// What `gauge` reads, counted in `runs` for a board's children.
pub fn measured(c: &Confined<'_, Assembly, Measure>, gauge: &Gauge, runs: &Runs) -> Said {
    let count = |n: usize| u64::try_from(n).unwrap();
    let (kind, ids) = match gauge {
        Gauge::Child(kind, ids) => (*kind, ids),
        Gauge::Grandchild(at, id) => {
            runs.one(usize::from(*at));
            return Ok(height(c, *id)?);
        }
        Gauge::Height(id) => return Ok(height(c, *id)?),
        Gauge::Exists(id) => return Ok(u64::from(c.exists(*id)?)),
        Gauge::Touching(id) => {
            return Ok(match c.neighbors::<Contact>(*id, 8)?.as_slice() {
                [] => 0,
                [only] => height(c, *only)?,
                _ => panic!("unexpected edge target"),
            })
        }
        Gauge::Key(key) => return Ok(u64::from(*key)),
    };
    runs.one(KINDS.iter().position(|k| *k == kind).unwrap());
    Ok(match kind {
        Kind::Row => height(c, ids[0])?,
        Kind::AbsentRow => {
            let absent = Id::keyed(SCOPE, b"absent");
            u64::from(c.find(absent)?.is_some())
        }
        Kind::Edges => count(c.neighbors::<Contact>(ids[0], 8)?.len()),
        Kind::EmptyRange => count(c.neighbors_in::<Contact>(ids[0], 8)?.len()),
        Kind::OneEdge => count(c.neighbors::<Contact>(ids[0], 1)?.len()),
        Kind::Probe => count(c.probe::<Areas>(&region())?.len()),
        Kind::Query => {
            let first = c.query(Low { ceiling: 4 })?;
            let mut seen = first.rows().len();
            if let Some(next) = first.next() {
                let page = c.query_after(Low { ceiling: 4 }, next)?;
                for row in page.rows() {
                    let last = row.value(Solid::HEIGHT)?.present().unwrap();
                    seen += usize::try_from(last).unwrap();
                }
            }
            count(seen)
        }
        Kind::Grandchildren => {
            let heights = [(8, ids[0]), (9, ids[1])].map(|(at, id)| Gauge::Grandchild(at, id));
            let heights = c.ask_each::<Measure>(&heights)?;
            let [tens, ones] = <[_; 2]>::try_from(heights).unwrap().map(answered);
            tens * 10 + ones
        }
    })
}

/// The answers of `gauges`, asked one by one or as one batch.
pub fn each<W: WorthProducer + Uses<Measure>>(
    c: &Confined<'_, Assembly, W>,
    gauges: &[Gauge],
    batch: bool,
) -> Result<Vec<u64>, Demanded<W::Refusal>> {
    let answers = match batch {
        true => c.ask_each::<Measure>(gauges)?,
        false => (gauges.iter())
            .map(|gauge| c.ask::<Measure>(gauge))
            .collect::<Result<_, _>>()?,
    };
    Ok(answers.into_iter().map(answered).collect())
}

/// Every child's answer, brought together.
pub fn brought<W: WorthProducer + Uses<Measure>>(
    c: &Confined<'_, Assembly, W>,
    fan: &Fan,
) -> Result<u64, Demanded<W::Refusal>> {
    let answers = each(c, &fan.of, fan.batch)?;
    Ok(answers.into_iter().fold(0, |sum, next| sum * 100 + next))
}

/// Every child's answer, added up.
pub fn summed(c: &Confined<'_, Assembly, Report>, fan: &Fan) -> Said {
    Ok(each(c, &fan.of, fan.batch)?.into_iter().sum())
}

pub fn height<W>(c: &Confined<'_, Assembly, W>, id: Id) -> Result<u64, Error> {
    Ok(u64::try_from(c.view(id)?.height).unwrap())
}

/// The parent's answer within `ctx`.
pub fn report(ctx: &JobContext<'_, Assembly>, fan: &Fan) -> Result<u64, Error> {
    Ok(answered(ctx.ask::<Report>(fan)?))
}

/// The same, saved with all it was given.
pub fn saved(
    home: &Home<Assembly>,
    ctx: &JobContext<'_, Assembly>,
    fan: &Fan,
) -> Result<u64, Error> {
    Ok(answered(home.memo_writer().ask::<Report>(ctx, fan)?))
}

/// A job on the session's head that may spend this much.
pub fn job(s: &Session<Assembly>, units: u64) -> worth_query_host::ManagedComputeJob<Assembly> {
    let stop = worth_query_host::CancellationSource::new().token();
    s.compute_job(budget(units, 1 << 20), stop).unwrap()
}

/// The board's parent on the head: how often it ran, its children's runs
/// and its answer.
pub fn observe(
    home: &Home<Assembly>,
    s: &Session<Assembly>,
    board: &Board,
    batch: bool,
) -> (u64, [u64; 10], u64) {
    let ask = || request(s, |ctx| report(ctx, &board.fan(batch))).unwrap();
    let (answer, parents) = runs::<Assembly, Report, _>(home, &s.pin().unwrap(), ask);
    (parents, board.runs(), answer)
}

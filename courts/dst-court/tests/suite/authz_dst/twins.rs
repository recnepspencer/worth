//! S8 non-interference over twin worlds. Two row sets that differ only in
//! what an observer may not see — whole rows it cannot read, sensitive
//! fields it lacks `ReadSensitive` for, optional values behind a sealed
//! secret — must produce identical observations through every disclosed
//! surface: projection, `DisclosedOptional`, `RowFilter`, `RowOrder`
//! pages, `Aggregate` and both BM25 corpora. What the observer may see is
//! decided by the brute-force oracle, never by the engine under test.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use dst_court::{Rng, Trace};
use worth_authz::{
    Ability, Aggregate, AggregateValue, Audience, Authorizer, DisclosedOptional, DisclosedRow,
    Disclosure, Error, FieldPolicy, Page, RankedRow, RowFilter, RowOrder, RowRef, RowShape,
    ScopedCorpus, SortDirection, TextDocument,
};
use worth_id::HomeId;
use worth_value::{
    seal_secret, KmsScope, LocalKmsProvider, SecretBinding, SecretEnvelope, SecretInput, Value,
};

use super::facts::{at, principal, row, Honest, ENTITIES, PRINCIPALS};
use super::{Sim, BRANCH};

const TITLE: usize = 0;
const AMOUNT: usize = 1;
const NOTE: usize = 2;
const SECRET: usize = 3;
const WORDS: [&str; 6] = ["alpha", "beta", "gamma", "delta", "omega", "sigma"];

type Rows = BTreeMap<RowRef, (Vec<Value>, [Option<i64>; 4])>;

fn shape() -> RowShape {
    RowShape::new([
        FieldPolicy::Open,
        FieldPolicy::Open,
        FieldPolicy::Sensitive,
        FieldPolicy::Secret,
    ])
}

/// A few sealed envelopes, made once. Sealing salts with the KMS's own
/// randomness; no observation ever depends on envelope bytes, since twins
/// share the envelope on every row whose secret summary is disclosed.
fn envelopes() -> &'static [SecretEnvelope] {
    static POOL: OnceLock<Vec<SecretEnvelope>> = OnceLock::new();
    POOL.get_or_init(|| {
        let provider = LocalKmsProvider::from_master_key([9; 32]);
        let scope = KmsScope::new("dst").expect("scope");
        (0..3_i64)
            .map(|plain| {
                let binding = SecretBinding {
                    home: HomeId::from_bytes([1; 16]),
                    entity: row(0).entity(),
                    aspect: "pay",
                    field: "salary",
                    scope: &scope,
                };
                seal_secret(
                    &provider,
                    binding,
                    &SecretInput::new(&plain).expect("encodes"),
                )
                .expect("sealed")
            })
            .collect()
    })
}

fn text(rng: &mut Rng) -> String {
    (0..rng.range(1, 4))
        .map(|_| *rng.pick(&WORDS).expect("a pick from a non-empty pool"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn values(rng: &mut Rng) -> (Vec<Value>, [Option<i64>; 4]) {
    let secret = Value::secret(
        rng.pick(envelopes())
            .expect("a pick from a non-empty pool")
            .clone(),
    );
    let fields = vec![
        Value::text(text(rng)),
        Value::Int(rng.range(0, 30) as i64),
        Value::text(text(rng)),
        secret,
    ];
    let optional = [0; 4].map(|_| rng.chance(1, 2).then(|| rng.below(5) as i64));
    (fields, optional)
}

fn filter() -> RowFilter {
    RowFilter::new([AMOUNT], |values| {
        Ok(matches!(values, [Value::Int(amount)] if *amount > 10))
    })
}

#[derive(Debug, PartialEq, Eq)]
struct Observation {
    visible: Vec<DisclosedRow>,
    optional: Vec<DisclosedOptional<i64>>,
    pages: Vec<Page>,
    aggregates: Vec<AggregateValue>,
    open_rank: Vec<RankedRow>,
    sensitive_rank: Vec<RankedRow>,
}

fn observe(sim: &Sim, who: worth_id::EntityId, rows: &Rows) -> Result<Observation, Error> {
    let policy = sim.policy();
    let honest = Honest(&sim.world);
    let access =
        Authorizer::new(&honest, &policy).access(Audience::new(who, BRANCH, at(sim.now)))?;
    let disclosure = Disclosure::at_head(access);
    let shape = shape();
    let mut visible = Vec::new();
    let mut optional = Vec::new();
    for (r, (fields, maybe)) in rows {
        if let Some(projected) = disclosure.project(*r, &shape, fields)? {
            visible.push(projected);
        }
        let seen = disclosure.row(*r, &shape)?;
        optional.extend((0..4).map(|field| seen.optional(field, || maybe[field])));
    }
    let matching = filter().retain(visible.clone())?;
    let order = RowOrder::new()
        .then_by(AMOUNT, SortDirection::Descending)
        .then_by(TITLE, SortDirection::Ascending);
    let mut pages = Vec::new();
    let mut cursor = None;
    loop {
        let page = order.page(matching.clone(), 3, cursor.as_ref())?;
        cursor = page.next().cloned();
        pages.push(page);
        if cursor.is_none() {
            break;
        }
    }
    let aggregates = [
        Aggregate::Count,
        Aggregate::CountDisclosed(NOTE),
        Aggregate::Sum(AMOUNT),
        Aggregate::Min(AMOUNT),
        Aggregate::Max(TITLE),
    ]
    .iter()
    .map(|aggregate| aggregate.over(&matching))
    .collect::<Result<_, _>>()?;
    let rank = |policy: FieldPolicy, field: usize| -> Result<Vec<RankedRow>, Error> {
        let mut corpus = ScopedCorpus::new(policy)?;
        for (r, (fields, _)) in rows {
            if let Some(Value::Text(words)) = fields.get(field) {
                corpus
                    .upsert(TextDocument::new(*r, words.split(' ')))
                    .expect("heap corpus");
            }
        }
        Ok(corpus.rank(&["alpha", "omega", "alpha"], &disclosure, 5)?)
    };
    Ok(Observation {
        visible,
        optional,
        pages,
        aggregates,
        open_rank: rank(FieldPolicy::Open, TITLE)?,
        sensitive_rank: rank(FieldPolicy::Sensitive, NOTE)?,
    })
}

/// One observer, one twin: every row or field the oracle says the
/// observer cannot see is redrawn, including malformed hidden rows.
pub fn check(sim: &Sim, rng: &mut Rng, trace: &mut Trace) {
    let rows: Rows = (0..ENTITIES).map(|e| (row(e), values(rng))).collect();
    let who = principal(rng.below(PRINCIPALS));
    let oracle = sim.oracle();
    let mut twin = rows.clone();
    for (r, (fields, maybe)) in twin.iter_mut() {
        let Ok(rights) = oracle.rights(who, *r) else {
            trace.note(format_args!(
                "S8 twin skipped: {who:?}'s rights on {r:?} are refused by the budget"
            ));
            return;
        };
        let (redrawn, redrawn_maybe) = values(rng);
        if !rights.contains(Ability::Read) {
            *fields = if rng.chance(1, 4) {
                vec![Value::Int(-1)]
            } else {
                redrawn
            };
            *maybe = redrawn_maybe;
            continue;
        }
        if !rights.contains(Ability::ReadSensitive) {
            fields[NOTE] = redrawn[NOTE].clone();
            maybe[NOTE] = redrawn_maybe[NOTE];
        }
        if !rights.contains(Ability::Reveal) {
            maybe[SECRET] = redrawn_maybe[SECRET];
        }
    }
    trace.note(format_args!("S8 twin for {who:?}"));
    assert_eq!(
        observe(sim, who, &twin),
        observe(sim, who, &rows),
        "S8: {who:?} distinguishes worlds that differ only in what it cannot see"
    );
}

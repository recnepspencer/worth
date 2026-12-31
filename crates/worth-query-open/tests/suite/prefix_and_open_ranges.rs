//! A text-prefix parameter and a bound on one side drive an ordered index
//! on their own, and the index answers exactly what a scan of an
//! unindexed copy of the same values answers: the empty prefix, multibyte
//! and surrogate-adjacent characters, `char::MAX`, and each comparison at
//! its own boundary. A withheld value is never matched, through the index
//! or not.

use std::collections::BTreeSet;
use worth_query_ops::OpsQueryPageExt;
use worth_query_ops::PinnedSnapshotOpsExt;

use worth_query_decl::lowering::WorthQuery;
use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, EntityId, EntityRef, RebacPolicy,
    WorthEntity, WorthQuery, WorthScalar,
};
use worth_query_host::{Acted, Draft, Error, Home, QueryPage, Run, Session, SnapshotRead};
use worth_query_open::{HomeConfig, RamDisk, RamMedia};
use worth_query_ops::QueryPlan;

use super::fixture::{clock, principal, text, EDITOR, HOME, VIEWER};

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthScalar)]
#[worth(name = "lex.token", max = 16)]
pub struct LexToken(BoundedString<16>);

fn token(value: &str) -> LexToken {
    LexToken::new(value).unwrap()
}

/// Every value twice: in an indexed field and in an unindexed copy.
#[derive(WorthEntity)]
#[worth(name = "lex.word")]
pub struct Word {
    pub keyed: LexToken,
    pub plain: BoundedString<16>,
    pub rank: i64,
    pub score: i64,
    #[worth(sensitive)]
    pub hidden: LexToken,
    #[worth(sensitive)]
    pub hidden_rank: i64,
}

#[derive(worth_query_decl::WorthIndex)]
#[worth(name = "lex.by_keyed", on = Word, ordered(keyed))]
pub struct ByKeyed;

#[derive(worth_query_decl::WorthIndex)]
#[worth(name = "lex.by_rank", on = Word, ordered(rank))]
pub struct ByRank;

#[derive(worth_query_decl::WorthIndex)]
#[worth(name = "lex.by_hidden", on = Word, ordered(hidden))]
pub struct ByHidden;

#[derive(worth_query_decl::WorthIndex)]
#[worth(name = "lex.by_hidden_rank", on = Word, ordered(hidden_rank))]
pub struct ByHiddenRank;

/// Declares a query of `Word` with one parameter of type `$ty` comparing
/// field `$on` by `$cmp`.
macro_rules! word_query {
    ($ident:ident, $name:literal, $on:ident, $cmp:literal, $ty:ty) => {
        #[derive(WorthQuery)]
        #[worth(name = $name, from = Word, ability = Read, limit = 500)]
        pub struct $ident {
            #[worth(on = $on, cmp = $cmp)]
            pub operand: $ty,
        }
    };
}

word_query!(
    KeyedPrefix,
    "lex.keyed_prefix",
    keyed,
    "starts_with",
    LexToken
);
word_query!(
    PlainPrefix,
    "lex.plain_prefix",
    plain,
    "starts_with",
    BoundedString<16>
);
word_query!(
    HiddenPrefix,
    "lex.hidden_prefix",
    hidden,
    "starts_with",
    LexToken
);
word_query!(RankAbove, "lex.rank_above", rank, ">", i64);
word_query!(RankFrom, "lex.rank_from", rank, ">=", i64);
word_query!(RankBelow, "lex.rank_below", rank, "<", i64);
word_query!(RankTo, "lex.rank_to", rank, "<=", i64);
word_query!(ScoreAbove, "lex.score_above", score, ">", i64);
word_query!(ScoreFrom, "lex.score_from", score, ">=", i64);
word_query!(ScoreBelow, "lex.score_below", score, "<", i64);
word_query!(ScoreTo, "lex.score_to", score, "<=", i64);
word_query!(HiddenFrom, "lex.hidden_from", hidden_rank, ">=", i64);

mod membership;
use membership::Ranks;

#[worth_query_host::action(name = "lex.seed_texts", writes(Word))]
pub fn seed_texts(w: &mut Draft<'_, Lexicon, SeedTexts>) -> Result<(), Error> {
    for (word, rank) in TEXTS.iter().zip(RANKS.iter().cycle()) {
        w.insert(Word {
            keyed: token(word),
            plain: text(word),
            rank: *rank,
            score: *rank,
            hidden: token(word),
            hidden_rank: *rank,
        })?;
    }
    Ok(())
}

#[worth_query_host::action(name = "lex.insert_rank_word", writes(Word))]
pub fn insert_rank_word(
    w: &mut Draft<'_, Lexicon, InsertRankWord>,
    rank: i64,
) -> Result<(), Error> {
    let word = text("rank");
    let tok = token("rank");
    w.insert(Word {
        keyed: tok.clone(),
        plain: word,
        rank,
        score: rank,
        hidden: tok,
        hidden_rank: rank,
    })
    .map(drop)
}

#[worth_query_host::action(name = "lex.rename_word", writes(Word))]
pub fn rename_word(
    w: &mut Draft<'_, Lexicon, RenameWord>,
    id: EntityRef<Word>,
    keyed: LexToken,
    plain: BoundedString<16>,
) -> Result<(), Error> {
    w.set(id, Word::KEYED, keyed)?;
    w.set(id, Word::PLAIN, plain)
}

worth_program! {
    pub struct Lexicon;
    name: "lex.core",



    declare: [
        ByKeyed, ByRank, ByHidden, ByHiddenRank, Word,
        SeedTexts, InsertRankWord, RenameWord,
        KeyedPrefix, PlainPrefix, HiddenPrefix, RankAbove, RankFrom, RankBelow, RankTo,
        ScoreAbove, ScoreFrom, ScoreBelow, ScoreTo, HiddenFrom, Ranks
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// The stored texts: empty, multibyte, either side of the surrogate gap,
/// `char::MAX` alone and after a prefix, and NUL.
const TEXTS: &[&str] = &[
    "",
    "a",
    "ab",
    "abc",
    "b",
    "z",
    "é",
    "éa",
    "日本",
    "日本語",
    "\u{D7FF}",
    "\u{D7FF}x",
    "\u{E000}",
    "\u{FFFF}",
    "\u{10FFFF}",
    "\u{10FFFF}\u{10FFFF}",
    "a\u{10FFFF}",
    "a\u{10FFFF}z",
    "\0",
    "\0a",
];

/// The stored numbers, the extremes among them.
const RANKS: &[i64] = &[i64::MIN, -3, -1, 0, 1, 2, 3, i64::MAX];

/// A home of words holding every text and rank, an editor's session on
/// it and a viewer's, who may not read the sensitive fields.
fn lexicon() -> (Home<Lexicon>, Session<Lexicon>, Session<Lexicon>) {
    let config = HomeConfig::new(HOME, clock(), worth_query_open::CursorKey::new([7; 32]));
    let (home, _) =
        worth_query_open::HomeBuilder::<Lexicon>::new(RamMedia::new(&RamDisk::new()), config)
            .open()
            .unwrap();
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    editor
        .act(Run::fresh(SeedTexts {}))
        .and_then(Acted::executed)
        .unwrap();
    for &rank in RANKS {
        editor
            .act(Run::fresh(InsertRankWord { rank }))
            .and_then(Acted::executed)
            .unwrap();
    }
    (home, editor, viewer)
}

/// The rows of `page`, as a set, with the plan it ran on.
fn found(page: &QueryPage<Word>) -> (BTreeSet<EntityId>, QueryPlan) {
    let rows = page.rows().iter().map(|row| row.entity()).collect();
    (rows, page.plan())
}

/// The rows whose stored text `pick` admits, as an oracle reads them
/// through the plain field.
fn rows_where(session: &Session<Lexicon>, pick: impl Fn(&str) -> bool) -> BTreeSet<EntityId> {
    let every = session
        .pin()
        .unwrap()
        .query(PlainPrefix { operand: text("") })
        .unwrap();
    (every.rows().iter())
        .filter(|row| {
            let value = row.value(Word::PLAIN).unwrap().present().unwrap();
            pick(value.as_str())
        })
        .map(|row| row.entity())
        .collect()
}

#[test]
fn a_prefix_runs_on_the_index_and_answers_exactly_what_a_scan_answers() {
    let (_home, editor, _) = lexicon();
    let pin = editor.pin().unwrap();
    let extra = [
        "",
        "x",
        "日",
        "\u{D7FF}",
        "a\u{10FFFF}",
        "\u{10FFFF}",
        "\u{10FFFF}\u{10FFFF}",
    ];
    for prefix in TEXTS.iter().chain(&extra) {
        let (indexed, plan) = found(
            &pin.query(KeyedPrefix {
                operand: token(prefix),
            })
            .unwrap(),
        );
        let (scanned, scan) = found(
            &pin.query(PlainPrefix {
                operand: text(prefix),
            })
            .unwrap(),
        );
        assert_eq!(
            plan,
            QueryPlan::Ordered {
                index: "lex.by_keyed"
            }
        );
        assert_eq!(scan, QueryPlan::Scan);
        assert_eq!(indexed, scanned, "prefix {prefix:?}");
        let oracle = rows_where(&editor, |stored| stored.starts_with(prefix));
        assert_eq!(indexed, oracle, "prefix {prefix:?}");
    }
    let everything = rows_where(&editor, |_| true);
    let (all, _) = found(&pin.query(KeyedPrefix { operand: token("") }).unwrap());
    assert_eq!(all, everything, "the empty prefix begins every text");
    // The index reads the prefix's rows alone, not every text after it.
    let pin = editor.pin().unwrap();
    let page = pin
        .query(KeyedPrefix {
            operand: token("a"),
        })
        .unwrap();
    let matching = rows_where(&editor, |stored| stored.starts_with('a')).len();
    assert_eq!(page.rows().len(), matching);
    assert_eq!(pin.rows_projected(), u64::try_from(matching).unwrap());
}

#[test]
fn a_bound_on_either_side_runs_on_the_index_at_each_boundary() {
    let (_home, editor, _) = lexicon();
    let pin = editor.pin().unwrap();
    let plan = QueryPlan::Ordered {
        index: "lex.by_rank",
    };
    let probes = RANKS
        .iter()
        .copied()
        .chain([-4, 4, i64::MIN + 1, i64::MAX - 1]);
    for at in probes {
        let pairs = [
            (
                pin.query(RankAbove { operand: at }),
                pin.query(ScoreAbove { operand: at }),
            ),
            (
                pin.query(RankFrom { operand: at }),
                pin.query(ScoreFrom { operand: at }),
            ),
            (
                pin.query(RankBelow { operand: at }),
                pin.query(ScoreBelow { operand: at }),
            ),
            (
                pin.query(RankTo { operand: at }),
                pin.query(ScoreTo { operand: at }),
            ),
        ];
        let mut answers = Vec::new();
        for (indexed, scanned) in pairs {
            let (indexed, ran) = found(&indexed.unwrap());
            let (scanned, scan) = found(&scanned.unwrap());
            assert_eq!((ran, scan), (plan, QueryPlan::Scan));
            assert_eq!(indexed, scanned, "bound {at}");
            answers.push(indexed);
        }
        // `>` and `>=` differ exactly by the rows equal to the bound, as do
        // `<` and `<=`; together a strict and a closed side cover all rows.
        let equal: BTreeSet<_> = answers[1].difference(&answers[0]).copied().collect();
        assert_eq!(equal, answers[3].difference(&answers[2]).copied().collect());
        let stored = RANKS.contains(&at);
        assert_eq!(!equal.is_empty(), stored, "bound {at}");
        let all = rows_where(&editor, |_| true);
        assert_eq!(&answers[0] | &answers[3], all, "bound {at}");
    }
}

#[test]
fn withheld_values_are_never_matched_through_an_index() {
    let (_home, editor, viewer) = lexicon();
    let everyone = rows_where(&editor, |_| true);
    let (seen, plan) = found(
        &editor
            .pin()
            .unwrap()
            .query(HiddenPrefix { operand: token("") })
            .unwrap(),
    );
    assert_eq!(plan, QueryPlan::Scan);
    assert_eq!(
        seen, everyone,
        "a reader of sensitive fields matches every text"
    );
    let (from, _) = found(
        &editor
            .pin()
            .unwrap()
            .query(HiddenFrom { operand: i64::MIN })
            .unwrap(),
    );
    assert_eq!(from, everyone);
    // The viewer sees every row, and no withheld text or number matches.
    let pin = viewer.pin().unwrap();
    assert_eq!(rows_where(&viewer, |_| true), everyone);
    for prefix in TEXTS {
        let page = pin
            .query(HiddenPrefix {
                operand: token(prefix),
            })
            .unwrap();
        assert_eq!(page.plan(), QueryPlan::Scan);
        assert!(
            page.rows().is_empty(),
            "prefix {prefix:?} matched a withheld text"
        );
    }
    for at in RANKS {
        let page = pin.query(HiddenFrom { operand: *at }).unwrap();
        assert_eq!(page.plan(), QueryPlan::Scan);
        assert!(
            page.rows().is_empty(),
            "bound {at} matched a withheld number"
        );
    }
}

/// The index and a scan answer alike after rows move across a prefix's
/// boundary, so the index is maintained rather than only built.
#[test]
fn a_prefix_answer_follows_edits_across_its_boundary() {
    let (_home, editor, _) = lexicon();
    let before = rows_where(&editor, |stored| stored.starts_with("ab"));
    let moved = *before.iter().next().unwrap();
    let id = worth_query_decl::EntityRef::<Word>::new(moved).unwrap();
    editor
        .act(Run::fresh(RenameWord {
            id,
            keyed: token("b"),
            plain: text("b"),
        }))
        .and_then(Acted::executed)
        .unwrap();
    let pin = editor.pin().unwrap();
    for prefix in ["a", "ab", "b"] {
        let (indexed, _) = found(
            &pin.query(KeyedPrefix {
                operand: token(prefix),
            })
            .unwrap(),
        );
        let (scanned, _) = found(
            &pin.query(PlainPrefix {
                operand: text(prefix),
            })
            .unwrap(),
        );
        assert_eq!(indexed, scanned, "prefix {prefix:?}");
        assert_eq!(indexed.contains(&moved), prefix == "b");
    }
}

#[test]
fn repr_u8_fieldless_enum_index_orders_exact_pred_and_succ_by_tag() {
    #[derive(
        Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, worth_query_decl::WorthBinaryValue,
    )]
    #[worth(name = "lex.priority")]
    #[repr(u8)]
    enum Priority {
        Low = 1,
        Mid = 2,
        High = 200,
    }

    #[derive(WorthEntity)]
    #[worth(name = "lex.ticket")]
    struct Ticket {
        priority: Priority,
    }

    #[derive(worth_query_decl::WorthIndex)]
    #[worth(name = "lex.ticket_by_priority", on = Ticket, ordered(priority))]
    struct TicketByPriority;

    #[worth_query_host::action(name = "lex.write_ticket", writes(Ticket))]
    fn write_tickets(
        w: &mut Draft<'_, TicketProgram, WriteTickets>,
    ) -> Result<(EntityId, EntityId, EntityId), Error> {
        let high = w.insert(Ticket {
            priority: Priority::High,
        })?;
        let low = w.insert(Ticket {
            priority: Priority::Low,
        })?;
        let mid = w.insert(Ticket {
            priority: Priority::Mid,
        })?;
        Ok((low.id(), mid.id(), high.id()))
    }

    worth_program! {
        struct TicketProgram;
        name: "lex.tickets",
        declare: [Ticket, TicketByPriority, WriteTickets],
        authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }

    let (home, _) = worth_query_open::HomeBuilder::<TicketProgram>::new(
        RamMedia::new(&RamDisk::new()),
        HomeConfig::new(HOME, clock(), worth_query_open::CursorKey::new([2; 32])),
    )
    .open()
    .unwrap();
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let (low_id, mid_id, high_id) = editor
        .act(Run::fresh(WriteTickets {}))
        .and_then(Acted::executed)
        .unwrap()
        .0;

    let pin = editor.pin().unwrap();
    let ids = |probe| -> Vec<EntityId> {
        pin.probe::<TicketByPriority>(probe)
            .unwrap()
            .into_iter()
            .map(|r| r.entity())
            .collect()
    };

    assert_eq!(ids(TicketByPriority::exact(Priority::Low)), vec![low_id]);
    assert_eq!(ids(TicketByPriority::exact(Priority::Mid)), vec![mid_id]);
    assert_eq!(ids(TicketByPriority::exact(Priority::High)), vec![high_id]);

    assert_eq!(ids(TicketByPriority::pred(Priority::Low)), vec![]);
    assert_eq!(ids(TicketByPriority::pred(Priority::Mid)), vec![low_id]);
    assert_eq!(ids(TicketByPriority::pred(Priority::High)), vec![mid_id]);

    assert_eq!(ids(TicketByPriority::succ(Priority::Low)), vec![mid_id]);
    assert_eq!(ids(TicketByPriority::succ(Priority::Mid)), vec![high_id]);
    assert_eq!(ids(TicketByPriority::succ(Priority::High)), vec![]);
}

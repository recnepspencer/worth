//! Interval and multikey index slots, extractor-fed keys read from blobs,
//! a paged BM25 corpus that survives a cold reopen without re-indexing,
//! and nested group membership answered by a closure. Every probe narrows
//! to its candidates only over open fields and never answers from a value
//! the audience cannot see (S8).

use sha2::{Digest, Sha256};
use worth_authz::{Ability, FieldPolicy, Grant, GrantTarget, Rights};
use worth_home::Home;
use worth_id::{EntityId, SchemaAspectId, ScopeKey, TableId};
use worth_relational::{AspectDecl, Error, ExtractInput, Extractor, IndexDecl, Schema, Tx, MAIN};
use worth_store::{RamDisk, RamMedia};
use worth_value::{BlobRef, Value};

use cad_graph_court::{clock, config, reader, READER, SCOPE};

const DOC: TableId = TableId::new(60);
/// Three open tag fields, multikey-indexed field by field.
const TAGS: SchemaAspectId = SchemaAspectId::new(60);
/// An open tag and a sensitive one, multikey-indexed.
const GUARDED: SchemaAspectId = SchemaAspectId::new(61);
/// `[low, high]`, interval-indexed.
const SPAN: SchemaAspectId = SchemaAspectId::new(62);
/// One blob of comma-separated keys, multikey-indexed through an extractor.
const BODY: SchemaAspectId = SchemaAspectId::new(63);
/// One text field, BM25-indexed.
const TEXT: SchemaAspectId = SchemaAspectId::new(64);
const ELSEWHERE: ScopeKey = ScopeKey::new(2);

fn split_blob(input: &ExtractInput<'_>) -> Result<Vec<Value>, Error> {
    let Some(Value::Blob(blob)) = input.fields().first() else {
        return Ok(Vec::new());
    };
    let bytes = input.blob(blob)?;
    Ok(String::from_utf8_lossy(&bytes)
        .split(',')
        .map(|key| Value::text(key.to_owned()))
        .collect())
}

fn probe_schema() -> Schema {
    let open = FieldPolicy::Open;
    Schema::builder()
        .table(DOC)
        .aspect(AspectDecl::fields(TAGS, DOC, &[open; 3]))
        .aspect(AspectDecl::fields(
            GUARDED,
            DOC,
            &[open, FieldPolicy::Sensitive],
        ))
        .aspect(AspectDecl::fields(SPAN, DOC, &[open; 2]))
        .aspect(AspectDecl::fields(BODY, DOC, &[open]))
        .aspect(AspectDecl::fields(TEXT, DOC, &[open]))
        .index(IndexDecl::Multikey { aspect: TAGS })
        .index(IndexDecl::Multikey { aspect: GUARDED })
        .index(IndexDecl::Interval {
            aspect: SPAN,
            low: 0,
            high: 1,
        })
        .index(IndexDecl::Multikey { aspect: BODY })
        .extract(BODY, Extractor::new(split_blob))
        .index(IndexDecl::Text {
            aspect: TEXT,
            field: 0,
        })
        .build()
        .expect("the probe schema is valid")
}

fn open(disk: &RamDisk) -> Home {
    Home::open(RamMedia::new(disk), probe_schema(), config(&clock()))
        .expect("the probe home opens")
        .0
}

fn text(value: &str) -> Value {
    Value::text(value.to_owned())
}

fn doc(
    tx: &mut Tx,
    scope: ScopeKey,
    aspect: SchemaAspectId,
    fields: Vec<Value>,
) -> Result<EntityId, Error> {
    let doc = tx.create(DOC, 1, scope)?;
    tx.put(doc, aspect, fields)?;
    Ok(doc)
}

#[test]
fn multikey_probes_narrow_to_posting_lists_and_never_answer_hidden_rows() {
    let home = open(&RamDisk::new());
    let (docs, _) = home
        .act(MAIN, |tx| {
            reader(tx)?;
            let red_big = doc(
                tx,
                SCOPE,
                TAGS,
                vec![text("red"), text("big"), Value::Int(12)],
            )?;
            let red = doc(
                tx,
                SCOPE,
                TAGS,
                vec![text("red"), text("small"), Value::Int(30)],
            )?;
            let blue_big = doc(
                tx,
                SCOPE,
                TAGS,
                vec![text("blue"), text("big"), Value::Int(15)],
            )?;
            let hidden = doc(
                tx,
                ELSEWHERE,
                TAGS,
                vec![text("red"), text("big"), Value::Int(14)],
            )?;
            for at in 0..50 {
                doc(
                    tx,
                    SCOPE,
                    TAGS,
                    vec![text("grey"), text("filler"), Value::Int(100 + at)],
                )?;
            }
            Ok([red_big, red, blue_big, hidden])
        })
        .unwrap();
    let [red_big, red, blue_big, _hidden] = docs;
    let view = home.view(MAIN, READER, None).unwrap();
    let sorted = |mut entities: Vec<EntityId>| {
        entities.sort_unstable();
        entities
    };

    assert_eq!(
        view.probe_exact(TAGS, &text("red")).unwrap(),
        sorted(vec![red_big, red])
    );
    let projected = view.rows_projected();
    assert_eq!(
        projected, 3,
        "the probe projected only red's three postings"
    );
    assert_eq!(
        view.probe_and(TAGS, &[text("big"), text("red")]).unwrap(),
        vec![red_big]
    );
    assert_eq!(
        view.probe_or(TAGS, &[text("blue"), text("small")]).unwrap(),
        sorted(vec![red, blue_big])
    );
    assert_eq!(
        view.probe_range(TAGS, &Value::Int(10), &Value::Int(20))
            .unwrap(),
        sorted(vec![red_big, blue_big])
    );
    assert!(view
        .probe_and(TAGS, &[text("red"), text("absent")])
        .unwrap()
        .is_empty());
}

#[test]
fn a_multikey_index_over_a_sensitive_field_answers_only_from_disclosed_keys() {
    let home = open(&RamDisk::new());
    let ((open_hit, _), _) = home
        .act(MAIN, |tx| {
            reader(tx)?;
            let open_hit = doc(tx, SCOPE, GUARDED, vec![text("open"), text("x")])?;
            let secret_only = doc(tx, SCOPE, GUARDED, vec![text("y"), text("classified")])?;
            Ok((open_hit, secret_only))
        })
        .unwrap();
    let view = home.view(MAIN, READER, None).unwrap();
    assert_eq!(
        view.probe_exact(GUARDED, &text("open")).unwrap(),
        vec![open_hit]
    );
    assert!(
        view.probe_exact(GUARDED, &text("classified"))
            .unwrap()
            .is_empty(),
        "a key only a withheld field holds was answered"
    );
    assert_eq!(
        view.rows_projected(),
        4,
        "over a sensitive field each probe checks every disclosed row"
    );
}

#[test]
fn an_inverted_key_range_answers_nothing_over_a_partly_withheld_aspect() {
    let home = open(&RamDisk::new());
    home.act(MAIN, |tx| {
        reader(tx)?;
        doc(tx, SCOPE, GUARDED, vec![Value::Int(15), Value::Int(12)])?;
        doc(tx, SCOPE, TAGS, vec![Value::Int(15), text("x"), text("y")])
    })
    .unwrap();
    let view = home.view(MAIN, READER, None).unwrap();
    for aspect in [GUARDED, TAGS] {
        assert!(view
            .probe_range(aspect, &Value::Int(20), &Value::Int(10))
            .unwrap()
            .is_empty());
    }
    assert_eq!(
        view.probe_range(GUARDED, &Value::Int(10), &Value::Int(20))
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn an_interval_index_answers_stabbing_points_across_a_cold_reopen() {
    let disk = RamDisk::new();
    let spans = {
        let home = open(&disk);
        let (spans, _) = home
            .act(MAIN, |tx| {
                reader(tx)?;
                [(0, 10), (5, 15), (20, 30)]
                    .into_iter()
                    .map(|(low, high)| {
                        doc(tx, SCOPE, SPAN, vec![Value::Int(low), Value::Int(high)])
                    })
                    .collect::<Result<Vec<_>, _>>()
            })
            .unwrap();
        let view = home.view(MAIN, READER, None).unwrap();
        let mut first_two = spans[..2].to_vec();
        first_two.sort_unstable();
        assert_eq!(view.stab(SPAN, &Value::Int(7)).unwrap(), first_two);
        home.checkpoint().unwrap();
        spans
    };
    let mut first_two = spans[..2].to_vec();
    first_two.sort_unstable();
    let home = open(&disk);
    let view = home.view(MAIN, READER, None).unwrap();
    assert_eq!(view.stab(SPAN, &Value::Int(7)).unwrap(), first_two);
    assert_eq!(view.stab(SPAN, &Value::Int(25)).unwrap(), vec![spans[2]]);
    assert!(view.stab(SPAN, &Value::Int(17)).unwrap().is_empty());
}

fn blob(home: &Home, bytes: &[u8]) -> Value {
    let id = home.blobs().put(bytes).unwrap();
    Value::blob(BlobRef::new(
        Sha256::digest(bytes).into(),
        id.to_bytes(),
        bytes.len() as u64,
    ))
}

#[test]
fn an_extractor_posts_the_keys_it_reads_from_a_blob_field() {
    let home = open(&RamDisk::new());
    let (first, second) = (blob(&home, b"alpha,beta"), blob(&home, b"beta,gamma"));
    let (docs, _) = home
        .act(MAIN, |tx| {
            reader(tx)?;
            Ok([
                doc(tx, SCOPE, BODY, vec![first])?,
                doc(tx, SCOPE, BODY, vec![second])?,
            ])
        })
        .unwrap();
    let view = home.view(MAIN, READER, None).unwrap();
    let mut both = docs.to_vec();
    both.sort_unstable();
    assert_eq!(view.probe_exact(BODY, &text("beta")).unwrap(), both);
    assert_eq!(
        view.probe_exact(BODY, &text("gamma")).unwrap(),
        vec![docs[1]]
    );

    let replaced = blob(&home, b"delta");
    home.act(MAIN, |tx| tx.put(docs[1], BODY, vec![replaced]))
        .unwrap();
    let view = home.view(MAIN, READER, None).unwrap();
    assert_eq!(
        view.probe_exact(BODY, &text("beta")).unwrap(),
        vec![docs[0]]
    );
    assert_eq!(
        view.probe_exact(BODY, &text("delta")).unwrap(),
        vec![docs[1]]
    );
}

#[test]
fn a_paged_text_corpus_reopens_cold_with_its_ranking_and_no_reindexing() {
    const DOCS: usize = 8_000;
    let disk = RamDisk::new();
    let ranked = {
        let home = open(&disk);
        home.act(MAIN, |tx| {
            reader(tx)?;
            for at in 0..DOCS {
                // Twenty matching documents however large the corpus, so
                // what a rank loads tracks the matches, not the corpus.
                let words = match at % (DOCS / 10) {
                    0 => "rare comet comet",
                    1 => "rare comet",
                    _ => "plain words everywhere",
                };
                doc(tx, SCOPE, TEXT, vec![text(words)])?;
            }
            doc(tx, ELSEWHERE, TEXT, vec![text("rare comet comet comet")])?;
            Ok(())
        })
        .unwrap();
        let ranked = home
            .view(MAIN, READER, None)
            .unwrap()
            .rank(TEXT, &["comet"], 5)
            .unwrap();
        home.checkpoint().unwrap();
        ranked
    };
    let home = open(&disk);
    let before = home.tree_loads().unwrap();
    let reopened = home
        .view(MAIN, READER, None)
        .unwrap()
        .rank(TEXT, &["comet"], 5)
        .unwrap();
    let loads = home.tree_loads().unwrap() - before;
    // What reading every text row once costs cold: a floor under any
    // re-index of the corpus.
    drop(home);
    let scan = open(&disk);
    let before = scan.tree_loads().unwrap();
    scan.view(MAIN, READER, None)
        .unwrap()
        .select(&worth_relational::Select::new(TEXT).page(1, None))
        .unwrap();
    let scanned = scan.tree_loads().unwrap() - before;
    drop(scan);
    println!(
        "cold BM25 rank over {DOCS} documents loaded {loads} tree nodes; one full scan loads {scanned}"
    );
    assert_eq!(
        reopened, ranked,
        "the cold corpus ranks as the live one did"
    );
    assert_eq!(reopened.len(), 5);
    assert!(
        loads < 120 && loads * 4 < scanned,
        "ranking a cold corpus loaded {loads} nodes against {scanned} for one scan: it was re-indexed"
    );
}

#[test]
fn nested_group_membership_grants_through_the_closure_and_revokes_with_its_edge() {
    const MEMBER: EntityId = EntityId::new(TableId::new(99), 7, 0);
    const TEAM: EntityId = EntityId::new(TableId::new(97), 1, 0);
    const ORG: EntityId = EntityId::new(TableId::new(97), 2, 0);
    const ORG_GRANT: EntityId = EntityId::new(TableId::new(98), 7, 0);
    let home = open(&RamDisk::new());
    let (row, _) = home
        .act(MAIN, |tx| {
            tx.set_principal(MEMBER, true)?;
            tx.add_member(MEMBER, TEAM)?;
            tx.add_member(TEAM, ORG)?;
            tx.grant(&Grant::allow(
                ORG_GRANT,
                ORG,
                Rights::of(&[Ability::Read]),
                GrantTarget::Scope(SCOPE),
            ))?;
            doc(tx, SCOPE, TAGS, vec![text("a"), text("b"), text("c")])
        })
        .unwrap();
    let sees = |home: &Home| {
        home.view(MAIN, MEMBER, None)
            .unwrap()
            .get(row, TAGS)
            .unwrap()
            .is_some()
    };
    assert!(sees(&home), "a member of a member of the grantee reads");
    home.act(MAIN, |tx| tx.remove_member(TEAM, ORG)).unwrap();
    assert!(!sees(&home), "the removed edge still granted");
    home.act(MAIN, |tx| tx.add_member(TEAM, ORG)).unwrap();
    assert!(sees(&home), "the restored edge did not grant");
}

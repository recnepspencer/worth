//! Executable conformance with `proofs/lean/HostSoundness/CacheRefinement.lean`:
//! the sheet, the script and the outcomes are read from the Lean source. The
//! script's lookups run through the memo on pinned snapshots, its refreshes
//! through one live fold and its authority writes through the governance
//! door of a real home, and every operation must observe what `cache_vector`
//! proves: the answer, whether the memo served it, and the rows the refresh
//! re-read. A revoked row is in neither cache's next answer.

use crate::suite::one_job::DemandOnce;
use worth_query_decl::EntityRef;
use worth_query_host::{
    Acted, EntityId, Folded, Grant, GrantTarget, Home, Live, Pace, PinnedSnapshot, RamDisk,
    RamMedia, Reading, Rights, Run, ScopeKey, Session, Timestamp,
};

use super::fixture::{
    config, entrant, grant, observed, open_on, part, principal, Cad, Edit, Memo, Part, PartCount,
    PartsByName, EDITOR, VIEWER,
};
use super::lean_vectors::{definition, items, numbers, vector};

const CACHE: &str = include_str!("../../../../proofs/lean/HostSoundness/CacheRefinement.lean");

/// The Lean `Outcome` of one operation.
#[derive(Debug, PartialEq)]
enum Outcome {
    /// A lookup's answer, and whether the memo served it.
    Answered {
        reused: bool,
        out: u64,
    },
    /// The fold's sum, and what its refresh touched.
    Folded {
        touch: Touch,
        sum: u64,
    },
    Done,
}

/// The Lean `Touch`: the rows a refresh re-read, or a rebuild.
#[derive(Debug, PartialEq)]
enum Touch {
    Reread(u64),
    Rebuilt,
}

impl Outcome {
    fn parse(literal: &str) -> Self {
        let words: Vec<&str> = literal.split_whitespace().collect();
        match words[..] {
            [".done"] => Self::Done,
            [".answered", reused, out] => Self::Answered {
                reused: reused == "true",
                out: out.parse().expect("an answer"),
            },
            [".folded", ".rebuilt", sum] => Self::Folded {
                touch: Touch::Rebuilt,
                sum: sum.parse().expect("a sum"),
            },
            [".folded", "(.reread", rows, sum] => Self::Folded {
                touch: Touch::Reread(numbers(rows)[0]),
                sum: sum.parse().expect("a sum"),
            },
            _ => panic!("unmodelled outcome {literal}"),
        }
    }
}

/// One row of `sheetRows`: its scope, and the value each commit that wrote
/// it left there.
struct Row {
    scope: ScopeKey,
    writes: Vec<(u64, u64)>,
}

impl Row {
    fn parse(literal: &str) -> Self {
        let row = items(literal);
        let writes = items(row[1]).into_iter().map(numbers);
        Self {
            scope: ScopeKey::__from_raw_storage(numbers(row[0])[0]),
            writes: writes.map(|write| (write[0], write[1])).collect(),
        }
    }

    fn written_at(&self, commit: u64) -> Option<i64> {
        let write = self.writes.iter().find(|(at, _)| *at == commit)?;
        Some(i64::try_from(write.1).expect("a value"))
    }
}

/// The Lean host as a real home: an editor who makes the sheet's commits,
/// and Alice, whose two caches the script reads.
struct Sheet {
    home: Home<Cad>,
    editor: Session<Cad>,
    alice: Session<Cad>,
    rows: Vec<Row>,
    ids: Vec<EntityRef<Part>>,
    /// Alice's snapshot of each commit, the first at index 0.
    pins: Vec<PinnedSnapshot<Cad>>,
    total: Live<Cad, PartsByName, Folded>,
}

impl Sheet {
    /// `opened`: the sheet at commit 1, with `aliceHome`'s one grant.
    fn open() -> Self {
        let home = open_on(RamMedia::new(&RamDisk::new()), config());
        let rows: Vec<Row> = items(definition(CACHE, "sheetRows"))
            .into_iter()
            .map(Row::parse)
            .collect();
        let editor = principal(&home, "editor", EDITOR);
        for row in &rows {
            let label = format!("editor@{}", row.scope.get());
            let target = GrantTarget::Scope(row.scope);
            grant(&home, (&label, editor), EDITOR, target);
        }
        let editor = home.session(editor).unwrap();
        let (ids, _) = editor
            .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
                let inserted = rows.iter().enumerate().map(|(at, row)| {
                    let value = row.written_at(1).expect("commit 1 writes every row");
                    w.in_scope(row.scope)
                        .insert(part(&format!("row {at}"), value, 0))
                });
                inserted.collect::<Result<Vec<_>, _>>()
            })
            .and_then(Acted::executed)
            .unwrap();
        let alice = entrant(&home, "subject 0");
        allow(&home, (1, alice), ScopeKey::__from_raw_storage(9), None);
        let alice = home.session(alice).unwrap();
        let live = alice.live(PartsByName, Pace::immediate()).unwrap();
        Self {
            pins: vec![alice.pin().unwrap()],
            total: live.fold(Part::X),
            home,
            editor,
            alice,
            rows,
            ids,
        }
    }

    /// One Lean `Op`, and what it observes.
    fn run(&mut self, op: &str) -> Outcome {
        let n = numbers(op);
        match op.split_whitespace().collect::<Vec<_>>()[..] {
            [".fold"] => self.fold(),
            [".read", _] => self.read(n[0]),
            [".commit", _] => self.commit(n[0]),
            [".write", "(.grant", ..] => {
                // `⟨subject, allow, delegable, validFrom, expiresAt, parent⟩`
                let holding = &op[op.find('⟨').expect("a holding")..op.len() - 1];
                let fields = items(holding);
                assert_eq!(
                    (fields[1], fields[2], fields[3], fields[5]),
                    ("true", "false", "none", "none"),
                    "a direct allow: {op}"
                );
                let who = self.subject(fields[0]);
                let expires = numbers(fields[4]).first().copied();
                allow(
                    &self.home,
                    (n[0], who),
                    ScopeKey::__from_raw_storage(n[1]),
                    expires,
                );
                Outcome::Done
            }
            [".write", "(.revoke", "(.scope", ..] => {
                let governance = self.home.governance();
                let id = governance.grant_id(format!("grant {}", n[1]).as_bytes());
                let scope = GrantTarget::Scope(ScopeKey::__from_raw_storage(n[0]));
                governance.revoke(scope, id).unwrap();
                Outcome::Done
            }
            _ => panic!("unmodelled {op}"),
        }
    }

    /// The principal standing for a model subject; Alice is subject 0.
    fn subject(&self, subject: &str) -> EntityId {
        match subject {
            "0" => self.alice.principal(),
            other => entrant(&self.home, &format!("subject {other}")),
        }
    }

    /// The memoized sum of the footprint's rows Alice sees at `commit`.
    fn read(&self, commit: u64) -> Outcome {
        let footprint: Vec<EntityRef<Part>> = numbers(definition(CACHE, "sheetFootprint"))
            .into_iter()
            .map(|row| self.ids[row as usize])
            .collect();
        let rows: Vec<EntityId> = footprint.iter().map(|id| id.id()).collect();
        let pin = &self.pins[commit as usize - 1];
        let (out, memo) = observed(&self.home, || {
            pin.ask_once::<PartCount>(Reading::for_rows(b"recipe 0", &rows), |reads, _| {
                footprint.iter().try_fold(0, |sum, &id| {
                    let seen = reads.exists(id)?.then(|| reads.view(id)).transpose()?;
                    Ok(sum + seen.map_or(0, |row| row.x as u64))
                })
            })
            .unwrap()
        });
        Outcome::Answered {
            reused: memo == Memo::Reused,
            out,
        }
    }

    /// Polls the live fold. A poll that evaluates nothing re-reads nothing.
    fn fold(&mut self) -> Outcome {
        let before = self.total.stats().evaluations;
        self.total.poll().unwrap();
        let stats = self.total.stats();
        let touch = match (stats.evaluations > before, stats.used_bulk_rebuild) {
            (false, _) => Touch::Reread(0),
            (true, false) => Touch::Reread(stats.last_rows_touched),
            (true, true) => Touch::Rebuilt,
        };
        let sum = self.total.folded().expect("a polled fold").sum;
        Outcome::Folded {
            touch,
            sum: u64::try_from(sum).expect("a sum"),
        }
    }

    /// Writes what the sheet's `commit` writes, and pins it as Alice.
    fn commit(&mut self, commit: u64) -> Outcome {
        assert_eq!(commit as usize, self.pins.len() + 1, "commits in order");
        let editor = &self.editor;
        editor
            .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
                let written = self.rows.iter().zip(&self.ids);
                let mut written =
                    written.filter_map(|(row, id)| Some((*id, row.written_at(commit)?)));
                written.try_for_each(|(id, value)| w.set(id, Part::X, value))
            })
            .and_then(Acted::executed)
            .unwrap();
        self.pins.push(self.alice.pin().unwrap());
        Outcome::Done
    }
}

/// Grant `id` of the model: `who` may read `scope`, until `expires` seconds.
fn allow(home: &Home<Cad>, (id, who): (u64, EntityId), scope: ScopeKey, expires: Option<u64>) {
    let governance = home.governance();
    let id = governance.grant_id(format!("grant {id}").as_bytes());
    let grant = Grant::allow(id, who, Rights::of(VIEWER), GrantTarget::Scope(scope));
    let grant = match expires {
        Some(at) => grant.expiring_at(Timestamp::from_unix_micros(at as i64 * 1_000_000)),
        None => grant,
    };
    governance.grant(&grant).unwrap();
}

#[test]
fn the_memo_and_the_live_fold_observe_what_cache_vector_proves() {
    let script = items(definition(CACHE, "cacheScript"));
    let expected = items(vector(CACHE, "cache_vector"));
    assert_eq!(script.len(), expected.len(), "one outcome per operation");
    let mut sheet = Sheet::open();
    for (at, (op, expected)) in script.into_iter().zip(expected).enumerate() {
        assert_eq!(
            sheet.run(op),
            Outcome::parse(expected),
            "operation {at}: {op}"
        );
    }
}

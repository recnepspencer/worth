//! Executable conformance with the Lean models in `proofs/lean/HostSoundness`:
//! each script, case and fixture is read from the Lean source, run through
//! production, and compared with the vector Lean proves (by `decide`, or by
//! the statement of a theorem about the fixture).

use worth_query_decl::{EntityId, EntityRef, Rights, Timestamp};
use worth_query_host::{Acted, Grant, GrantTarget, Home, Run, Session, SnapshotRead};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::PinnedSnapshotOpsExt;

use super::fixture::{config, entrant, open_on, part, Cad, Edit, Part, EDITOR, SCOPE, VIEWER};
use super::tier_one_producers::{
    builder, complete, principal, Edit as SheetEdit, Locked, Lockers, Panel, UnitPrice,
};

const EXPOSURE: &str = include_str!("../../../../proofs/lean/HostSoundness/Tier1Exposure.lean");
const POSTURE: &str = include_str!("../../../../proofs/lean/HostSoundness/PostureSoundness.lean");

mod delegation;
mod keyed;

/// The body of the Lean definition `name`: the rest of its line and the
/// indented lines continuing it.
pub(super) fn definition<'a>(lean: &'a str, name: &str) -> &'a str {
    let start = lean
        .find(&format!("\ndef {name} "))
        .unwrap_or_else(|| panic!("Lean defines {name}"));
    let body = &lean[start + 1..];
    let body = &body[body.find(":=").expect("a body") + 2..];
    let end = body
        .match_indices('\n')
        .map(|(at, _)| at)
        .find(|&at| !body[at + 1..].starts_with(' '))
        .unwrap_or(body.len());
    &body[..end]
}

/// The statement of the Lean theorem `name`, up to its proof.
fn statement<'a>(lean: &'a str, name: &str) -> &'a str {
    let start = lean
        .find(&format!("\ntheorem {name} "))
        .unwrap_or_else(|| panic!("Lean states {name}"));
    let body = &lean[start + 1..];
    &body[..body.find(":= by").expect("a proof")]
}

/// The right-hand side of the equation theorem `name` states.
pub(super) fn vector<'a>(lean: &'a str, name: &str) -> &'a str {
    let stated = statement(lean, name);
    stated[stated.rfind(" =").expect("an equation") + 2..].trim()
}

/// Every natural number in `text`, in order.
pub(super) fn numbers(text: &str) -> Vec<u64> {
    text.split(|c: char| !c.is_ascii_digit())
        .filter(|digits| !digits.is_empty())
        .map(|digits| digits.parse().expect("a number"))
        .collect()
}

/// The comma-separated items of the bracketed Lean literal `text`.
pub(super) fn items(text: &str) -> Vec<&str> {
    let text = text.trim();
    let inner = &text[text.chars().next().map_or(0, char::len_utf8)..];
    let inner = &inner[..inner.len() - text.chars().last().map_or(0, char::len_utf8)];
    let (mut depth, mut from, mut out) = (0_i32, 0, Vec::new());
    for (at, c) in inner.char_indices() {
        match c {
            '[' | '(' | '⟨' => depth += 1,
            ']' | ')' | '⟩' => depth -= 1,
            ',' if depth == 0 => {
                out.push(inner[from..at].trim());
                from = at + 1;
            }
            _ => {}
        }
    }
    let last = inner[from..].trim();
    out.extend((!last.is_empty()).then_some(last));
    out
}

/// The policy rank of a Lean `Read`'s field, as `Tier1Exposure.rank`.
fn rank(field: &str) -> u64 {
    match field {
        ".open" => 0,
        ".sensitive" => 1,
        ".secret" => 2,
        other => panic!("unmodelled policy {other}"),
    }
}

/// Registers the production producer whose reads are the Lean case's
/// `(subject, reads)` and observes `(admitted, rank)` where production
/// shows it: a registration refused folds to `Secret` (rank 2); a commit
/// refused passed registration, so its rank is below `Secret` and
/// production never discloses it (`None`); an admitted output is disclosed
/// as sensitive when a `Read`-only viewer is withheld it.
fn register(subject: u64, reads: &[(u64, u64)]) -> (bool, Option<u64>) {
    let fields: Vec<u64> = reads.iter().map(|&(_, field)| field).collect();
    if fields.contains(&2) {
        let media = RamMedia::new(&RamDisk::new());
        let refused = (worth_query_open::HomeBuilder::<Lockers>::new(media, config()))
            .bind_producer::<Locked>(|reads, id| {
                Ok(i64::from(
                    reads
                        .scoped::<super::tier_one_producers::LockerCode>()
                        .exists(id)?,
                ))
            })
            .open();
        assert!(matches!(refused, Err(ref e) if e.code() == "HOST_DECLARATION"));
        return (false, Some(2));
    }
    if reads.iter().any(|&(row, _)| row != subject) {
        let neighbour = builder().bind_producer::<UnitPrice>(|reads, id| {
            let id = id.id();
            let other = EntityId::new(id.table(), id.slot() ^ 1, 0);
            let other = EntityRef::<Panel>::new(other).unwrap();
            Ok(reads.read_field(other, Panel::COST)?)
        });
        let (home, _) = neighbour.open().unwrap();
        let editor = principal(&home, "editor", EDITOR);
        let row = || Panel {
            width: 1,
            height: 1,
            cost: 1,
        };
        let refused = editor
            .act(Run::fresh(editor.principal(), SheetEdit {}), |w, _| {
                w.insert(row())
            })
            .and_then(Acted::executed);
        assert!(matches!(
            refused,
            Err(ref __e) if __e.code() == "HOST_PRODUCER_DEFECT"));
        return (false, None);
    }
    // Panel's own fields: width and height open, cost sensitive.
    let mut policies = fields;
    policies.sort_unstable();
    policies.dedup();
    assert_eq!(policies, [0, 1], "a subject-row read of Panel's fields");
    let (home, _) = complete().open().unwrap();
    let editor = principal(&home, "editor", EDITOR);
    let row = || Panel {
        width: 3,
        height: 4,
        cost: 1200,
    };
    let id = editor
        .act(Run::fresh(editor.principal(), SheetEdit {}), |w, _| {
            w.insert(row())
        })
        .and_then(Acted::executed)
        .unwrap()
        .0;
    let priced = editor.pin().unwrap().output::<UnitPrice>(id);
    assert_eq!(priced.unwrap(), Some(100));
    let viewer = principal(&home, "viewer", VIEWER);
    let withheld = matches!(
        viewer.pin().unwrap().output::<UnitPrice>(id),
        Err(ref e) if e.code() == "HOST_WITHHELD");
    (true, Some(u64::from(withheld)))
}

#[test]
fn every_exposure_case_registers_as_exposure_vector_decides() {
    let expected: Vec<(bool, u64)> = items(vector(EXPOSURE, "exposure_vector"))
        .into_iter()
        .map(|pair| {
            let pair = items(pair);
            (pair[0] == "true", numbers(pair[1])[0])
        })
        .collect();
    let cases = items(definition(EXPOSURE, "exposureCases"));
    assert_eq!(cases.len(), expected.len(), "one outcome per case");
    for (case, (admitted, ranked)) in cases.into_iter().zip(expected) {
        let case = items(case);
        let reads: Vec<(u64, u64)> = items(case[1])
            .into_iter()
            .map(|read| {
                let read = items(read);
                (numbers(read[0])[0], rank(read[1]))
            })
            .collect();
        let (seen, rank) = register(numbers(case[0])[0], &reads);
        assert_eq!(seen, admitted, "{case:?}");
        match rank {
            Some(rank) => assert_eq!(rank, ranked, "{case:?}"),
            None => assert!(
                ranked < 2,
                "a registered producer folds below Secret: {case:?}"
            ),
        }
    }
}

/// A Lean `Holding` literal `⟨subject, allow, delegable, validFrom,
/// expiresAt, parent⟩` as a production grant `id` on the shared scope,
/// held by a subject that may enter `MAIN`, which discloses no row.
fn holding(home: &Home<Cad>, id: u64, literal: &str) -> EntityId {
    let fields = items(literal);
    assert_eq!(fields.len(), 6, "{literal}");
    assert_eq!(
        (fields[1], fields[2], fields[3], fields[5]),
        ("true", "false", "none", "none")
    );
    let who = entrant(home, &format!("subject {}", fields[0]));
    let grant_id = worth_query_host::grant_named(format!("grant {id}").as_bytes());
    let grant = Grant::allow(grant_id, who, Rights::of(VIEWER), GrantTarget::Scope(SCOPE));
    let grant = match numbers(fields[4]).first() {
        Some(&expires) => {
            grant.expiring_at(Timestamp::from_unix_micros(expires as i64 * 1_000_000))
        }
        None => grant,
    };
    home.govern(|tx| tx.grant(&grant)).unwrap();
    who
}

/// `aliceHome`, its one grant (`id` on `scope`, the shared production
/// scope) and Alice's `Holding`, as a production home holding a row of
/// that scope; with the grant's `(id, scope)`.
fn alice_home() -> (Home<Cad>, Session<Cad>, EntityRef<Part>, (u64, u64)) {
    let grants = definition(POSTURE, "aliceHome");
    let grants = &grants[grants.find("grants").expect("aliceHome grants")..];
    let id = numbers(&grants[grants.find("i =").expect("a grant id")..])[0];
    let scope = numbers(&grants[grants.find(".scope").expect("a scope target")..])[0];
    let home = open_on(RamMedia::new(&RamDisk::new()), config());
    let alice = holding(&home, id, definition(POSTURE, "aliceReads"));
    let editor = home
        .session(super::fixture::principal(&home, "editor", EDITOR))
        .unwrap();
    let row = editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            w.insert(part("row59", 5, 9))
        })
        .and_then(Acted::executed)
        .unwrap()
        .0;
    let alice = home.session(alice).unwrap();
    (home, alice, row, (id, scope))
}

#[test]
fn revoking_alices_grant_moves_her_posture_as_revocation_moves_posture_states() {
    let stated = statement(POSTURE, "revocation_moves_posture");
    let revoke = &stated[stated.find(".revoke").expect("a revocation")..];
    let (scope, id) = (numbers(revoke)[0], numbers(revoke)[1]);
    let (home, alice, row, alices) = alice_home();
    assert_eq!((id, scope), alices, "the revocation removes alice's grant");
    assert!(
        stated.contains("row59 now ≠") && stated.contains("posture plain aliceHome 0 0 now head ≠"),
        "the theorem moves both what alice sees and her posture: {stated}"
    );
    let before = alice.pin().unwrap();
    assert!(before.exists(row).unwrap(), "alice sees row59");
    let posture = before.disclosure_fingerprint().unwrap();
    let grant_id = worth_query_host::grant_named(format!("grant {id}").as_bytes());
    home.govern(|tx| tx.revoke(GrantTarget::Scope(SCOPE), grant_id))
        .unwrap();
    let after = alice.pin().unwrap();
    assert!(!after.exists(row).unwrap(), "and no longer does");
    assert_ne!(after.disclosure_fingerprint().unwrap(), posture);
}

#[test]
fn granting_bob_keeps_alices_posture_as_bob_grant_keeps_alice_posture_states() {
    let stated = statement(POSTURE, "bob_grant_keeps_alice_posture");
    let granted = &stated[stated.find(".grant").expect("a grant")..];
    let (id, scope) = (numbers(granted)[0], numbers(granted)[1]);
    let bob = &granted[granted.find('⟨').expect("bob's holding")..];
    let bob = &bob[..bob.find('⟩').expect("a closed holding") + '⟩'.len_utf8()];
    assert!(stated.contains(" = posture pol aliceHome"), "{stated}");
    let (home, alice, _, (alices, on)) = alice_home();
    assert!(
        id != alices && scope == on,
        "another grant on alice's scope"
    );
    let before = alice.pin().unwrap().disclosure_fingerprint().unwrap();
    holding(&home, id, bob);
    assert_eq!(
        alice.pin().unwrap().disclosure_fingerprint().unwrap(),
        before
    );
}

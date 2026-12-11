//! A field withheld from a reader never tells it whether the field is set
//! (S8): a clerk who may not read social security numbers nor reveal PINs
//! observes an account whose number is first written (and its unique key
//! first derived), or whose PIN is first sealed, exactly as its twin whose
//! number and PIN never are: on the change stream, in a commit diff, in a
//! merge preview's landed values and in the account's stamp.

use worth_query_decl::EntityRef;
use worth_query_host::{
    Ability, ChangeKind, Frame, KmsScope, LocalKmsProvider, Resolutions, Stamp, MAIN,
};

use super::super::fixture::text;
use super::program::{act, home, member, open_account, open_hub, Account, Teller, NORTH, TELLER};

/// What a clerk may do: read and preview merges, never sensitive fields.
const CLERK: &[Ability] = &[Ability::Read, Ability::Merge];

/// Everything the clerk observes of the edit.
#[derive(Debug, Eq, PartialEq)]
struct Observed {
    streamed: Vec<(&'static str, ChangeKind)>,
    diffed: Vec<(&'static str, ChangeKind)>,
    landed: String,
    stamp: Stamp,
}

/// What the relabel also writes that the clerk may not observe.
#[derive(Clone, Copy)]
enum Hidden {
    Nothing,
    Number,
    Pin,
}

/// The clerk's observations of a relabel on a fork, merged into main,
/// which also writes `hidden`.
fn observed(hidden: Hidden) -> Observed {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let clerk = member(&home, "clerk", CLERK);
    let north: EntityRef<Account> =
        open_account(&teller, NORTH, open_hub(&teller), "north").account;
    let mut stream = clerk.changes().unwrap();
    stream.poll().unwrap();
    let from = clerk.pin().unwrap().commit();
    let fork = teller.branches().create("fork").unwrap();
    teller.branches().switch(fork).unwrap();
    act::<Teller, _>(&teller, |w| {
        w.set(north, Account::LABEL, text("renamed"))?;
        match hidden {
            Hidden::Nothing => Ok(()),
            Hidden::Number => w.set(north, Account::SSN, Some(text("078-05-1120"))),
            Hidden::Pin => {
                let keys = LocalKmsProvider::from_master_key([9; 32]);
                let kms = KmsScope::new("bank.account").unwrap();
                w.seal(north, Account::PIN, &text("1234"), (&keys, &kms))
            }
        }
    })
    .unwrap();
    teller.branches().switch(MAIN).unwrap();
    let review = clerk.branches().preview_merge(fork, &Resolutions::new());
    let landed = format!("{:?}", review.unwrap().landed_values());
    let branches = teller.branches();
    let digest = branches
        .preview_merge(fork, &Resolutions::new())
        .unwrap()
        .digest();
    branches
        .merge_branch(fork, &Resolutions::new(), Some(digest), None)
        .unwrap();
    let rows = |changes: &[worth_query_host::RowChange]| {
        (changes.iter())
            .map(|change| (change.row, change.kind))
            .collect()
    };
    let Frame::Delta(streamed) = stream.poll().unwrap() else {
        panic!("the relabel is a change");
    };
    let to = clerk.pin().unwrap().commit();
    Observed {
        streamed: rows(&streamed),
        diffed: rows(&clerk.diff_commits(from, to).unwrap()),
        landed,
        stamp: clerk.pin().unwrap().stamp(north).unwrap().unwrap(),
    }
}

#[test]
fn a_clerk_cannot_tell_a_first_written_number_from_none() {
    let written = observed(Hidden::Number);
    assert_eq!(written, observed(Hidden::Nothing));
    let relabelled = ChangeKind::Updated {
        aspect_mask: 1 << (Account::LABEL.index() + 1),
    };
    assert_eq!(written.streamed, vec![("bank.account", relabelled)]);
}

#[test]
fn a_clerk_cannot_tell_a_first_sealed_pin_from_none() {
    assert_eq!(observed(Hidden::Pin), observed(Hidden::Nothing));
}

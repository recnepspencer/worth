//! One held view and what it must keep answering: its rows and their order
//! in the index, at its own commit and at the oldest one of its history.

use std::collections::BTreeMap;
use std::sync::Arc;

use worth_home::Home;
use worth_id::{BranchId, CommitId, EntityId};
use worth_relational::ReadView;
use worth_value::Value;

use super::{must, Crash, AUDITOR, BODY, NOTE, OPERATOR, SECRET};

/// Each note's body and secret.
pub(super) type Rows = BTreeMap<EntityId, [Arc<str>; 2]>;

/// A commit and the notes it holds.
pub(super) type Version = (CommitId, Arc<Rows>);

pub(super) struct Held {
    view: ReadView,
    pub(super) branch: BranchId,
    own: Version,
    oldest: Version,
    secrets: bool,
}

impl Held {
    /// A view of `branch`, whose commits are `history`, as the operator if
    /// it shows `secrets` and as the auditor otherwise.
    pub(super) fn open(
        home: &Home,
        (branch, history): (BranchId, &[Version]),
        secrets: bool,
    ) -> Result<Self, Crash> {
        let principal = if secrets { OPERATOR } else { AUDITOR };
        let view = must(home.view(branch, principal, None), None, "a view")?;
        let (own, oldest) = (history.last(), history.first());
        let own = own.expect("a branch has a commit").clone();
        assert_eq!(view.commit(), own.0, "a view opens on the head");
        Ok(Self {
            view,
            branch,
            oldest: oldest.unwrap_or(&own).clone(),
            own,
            secrets,
        })
    }

    pub(super) fn commit(&self) -> CommitId {
        self.own.0
    }

    /// Whether the view also answers for an earlier commit.
    pub(super) fn looks_back(&self) -> bool {
        self.oldest.0 != self.own.0
    }

    pub(super) fn check(&self) -> Result<(), Crash> {
        self.reads(&self.view, &self.own.1)?;
        if self.looks_back() {
            let (commit, rows) = &self.oldest;
            let view = must(self.view.revision(*commit), None, "an earlier commit")?;
            self.reads(&view, rows)?;
        }
        Ok(())
    }

    fn reads(&self, view: &ReadView, rows: &Rows) -> Result<(), Crash> {
        let notes = must(view.entities(NOTE, None), None, "a held view's rows")?;
        assert!(notes.iter().eq(rows.keys()), "a held view lists {notes:?}");
        let ordered = must(view.ordered(BODY, 0, Value::text("")..), None, "its order")?;
        let mut wanted: Vec<_> = rows.iter().map(|(note, [body, _])| (body, *note)).collect();
        wanted.sort();
        assert!(
            ordered.iter().eq(wanted.iter().map(|(_, note)| note)),
            "a held view orders {ordered:?}"
        );
        for (note, [body, secret]) in rows {
            let secret = self.secrets.then_some(secret);
            for (aspect, wanted) in [(BODY, Some(body)), (SECRET, secret)] {
                let row = must(view.get(*note, aspect), None, "a held view's row")?
                    .unwrap_or_else(|| panic!("a held view lost {note:?}"));
                assert!(
                    row.fields()[0].value() == wanted.cloned().map(Value::text).as_ref(),
                    "a held view reads another {aspect:?} of {note:?}"
                );
            }
        }
        Ok(())
    }
}

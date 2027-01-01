//! Evidence follows a single line. The suffix visited newest first and
//! an already checked prefix contribute the same absorbing change bit.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub(crate) enum LineOrigin {
        Asking,
        Target,
        Source,
        Missing,
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub(crate) enum LineEpoch {
        Same,
        Compare,
        Retire,
    }

    /// Applicability of a recorded answer at one committed branch revision.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum StandingVerdict {
        Current,
        Retired,
        Expired,
        ForeignLine,
    }
}

verus_fn! {
    pub(crate) fn line_write(restamped: bool) -> (written: bool);
    ensures { written == !restamped, }
    body { !restamped }
}

verus_fn! {
    /// Whole-relation adjacency diffs require one placement epoch. Other
    /// observations can still be compared directly after a scope move.
    pub(crate) fn line_epoch(crossed: bool, whole_relation: bool) -> (step: LineEpoch);
    ensures {
        (step == LineEpoch::Same) == !crossed,
        (step == LineEpoch::Retire) == (crossed && whole_relation),
        (step == LineEpoch::Compare) == (crossed && !whole_relation),
    }
    body {
        if !crossed {
            LineEpoch::Same
        } else if whole_relation {
            LineEpoch::Retire
        } else {
            LineEpoch::Compare
        }
    }
}

verus_fn! {
    /// A replay cannot establish the asking write. Unchanged target
    /// evidence wins ties. Otherwise only the matching source can carry it.
    pub(crate) fn line_origin(written: bool, on_basis: bool, original: bool, target_kept: bool, source_kept: bool) -> (origin: LineOrigin);
    ensures {
        (origin == LineOrigin::Asking) == (written && on_basis && original),
        (origin == LineOrigin::Target) == ((!written || target_kept) && !(written && on_basis && original)),
        (origin == LineOrigin::Source) == (written && !(on_basis && original) && !target_kept && source_kept),
        (origin == LineOrigin::Missing) == (written && !(on_basis && original) && !target_kept && !source_kept),
    }
    body {
        if written && on_basis && original {
            LineOrigin::Asking
        } else if !written || target_kept {
            LineOrigin::Target
        } else if source_kept {
            LineOrigin::Source
        } else {
            LineOrigin::Missing
        }
    }
}

verus_fn! {
    /// Whether one step must settle some of what a line rests on: its own
    /// reads, or the answers it was given. A crossing of either is met where
    /// it happened, since a later one may put the old value back. A log of
    /// the target says nothing of a source or of another placement.
    pub(crate) fn line_owes(retired: bool, epoch: LineEpoch, source: bool, crossed: bool) -> (owes: bool);
    ensures {
        retired ==> !owes,
        epoch == LineEpoch::Retire ==> !owes,
        !retired && epoch == LineEpoch::Compare ==> owes,
        !retired && epoch == LineEpoch::Same ==> owes == (source || crossed),
    }
    body {
        !retired
            && match epoch {
                LineEpoch::Retire => false,
                LineEpoch::Compare => true,
                LineEpoch::Same => source || crossed,
            }
    }
}

verus_fn! {
    pub(crate) fn line_step(retired: bool, differs: bool) -> (next: bool);
    ensures {
        retired ==> next,
        differs ==> next,
        !retired && !differs ==> !next,
    }
    body { retired || differs }
}

verus_fn! {
    /// A stored prefix is usable only at its own commit under its own
    /// disclosure. Joining it cannot erase a change in the newer suffix.
    pub(crate) fn checked_prefix(matches_place: bool, prefix: bool, suffix: bool) -> (joined: Option<bool>);
    ensures {
        !matches_place ==> joined == None::<bool>,
        matches_place ==> joined == Some(prefix || suffix),
    }
    body {
        if matches_place { Some(line_step(suffix, prefix)) } else { None }
    }
}

verus_fn! {
    pub(crate) fn line_verdict(found: bool, retired: bool, now: i64, deadline: Option<i64>) -> (result: StandingVerdict);
    ensures {
        (result == StandingVerdict::ForeignLine) == !found,
        (result == StandingVerdict::Retired) == (found && retired),
        (result == StandingVerdict::Expired) == (found && !retired && (deadline matches Some(end) && end <= now)),
        (result == StandingVerdict::Current) == (found && !retired && (deadline matches Some(end) ==> now < end)),
    }
    body {
        if !found {
            StandingVerdict::ForeignLine
        } else if retired {
            StandingVerdict::Retired
        } else {
            match deadline {
                Some(end) if now < end => StandingVerdict::Current,
                Some(_) => StandingVerdict::Expired,
                None => StandingVerdict::Current,
            }
        }
    }
}

verus_fn! {
    /// The final candidate must retain the evidence and leave the
    /// observations relied upon in this action untouched.
    pub(crate) fn line_seals(stamped: bool, crossed: bool, epoch: LineEpoch) -> (ok: bool);
    ensures { ok <==> stamped && !crossed && epoch != LineEpoch::Retire, }
    body { stamped && !crossed && !matches!(epoch, LineEpoch::Retire) }
}

verus_fn! {
    /// A hit on either side survives later pages, independently.
    pub(crate) fn line_crossings(prior: (bool,bool), page: (bool,bool)) -> (hits: (bool,bool));
    ensures {
        hits.0 <==> prior.0 || page.0,
        hits.1 <==> prior.1 || page.1,
    }
    body { (prior.0 || page.0, prior.1 || page.1) }
}

verus_fn! {
    /// An answer's stored subject must be its write-authority subject.
    pub(crate) fn same_subject(typed: u128, witness: u128) -> (aligned: bool);
    ensures { aligned == (typed == witness), }
    body { typed == witness }
}

verus_fn! {
    /// Imported rows still need subject authority. A dispatched supplier
    /// acts on the asker's right, but only for its bound question.
    pub(crate) fn admit_witnessed(landed: bool, acts_on: bool, dispatched: bool, writable: bool) -> (ok: bool);
    ensures { ok == ((landed || acts_on) && (dispatched || writable)), }
    body { (landed || acts_on) && (dispatched || writable) }
}

verus_fn! {
    /// Only an owned line may release tiles. A supplied answer must be
    /// retired or expired. A withdrawal must also remove its directory.
    pub(crate) fn release_family(standing: StandingVerdict, supplied: bool, directory_empty: bool) -> (ok: bool);
    ensures {
        ok == (standing != StandingVerdict::ForeignLine
            && ((supplied && (standing == StandingVerdict::Retired || standing == StandingVerdict::Expired))
                || (!supplied && directory_empty))),
    }
    body {
        !matches!(standing, StandingVerdict::ForeignLine)
            && if supplied {
                matches!(standing, StandingVerdict::Retired | StandingVerdict::Expired)
            } else {
                directory_empty
            }
    }
}

verus_fn! {
    /// An unanswered question may still stand. A case needs the value too.
    pub(crate) fn citable(standing: StandingVerdict, supplied: bool) -> (ok: bool);
    ensures { ok == (standing == StandingVerdict::Current && supplied), }
    body { supplied && matches!(standing, StandingVerdict::Current) }
}

verus_items! {
    /// Only Judge may start a standing walk. A tie disqualifies both rows.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub(crate) enum AnswerChoice {
        Skip,
        Tie,
        Judge,
    }
}

verus_fn! {
    /// Fold a reverse posting into a single pending candidate. Rank zero
    /// denotes an empty prefix. Never fall back to a superseded row if
    /// the newest disclosed ask is open, expired or retired.
    pub(crate) fn current_answer_unique_and_disclosed(
        subject: u128, header: u128, disclosed: bool, newest: u64, rank: u64
    ) -> (choice: AnswerChoice);
    ensures {
        (choice == AnswerChoice::Judge) == (disclosed && header == subject && rank > newest),
        (choice == AnswerChoice::Tie) == (disclosed && header == subject && rank == newest),
        (!disclosed || header != subject || rank < newest) ==> choice == AnswerChoice::Skip,
        choice == AnswerChoice::Judge ==> disclosed && newest < rank,
    }
    body {
        if !disclosed || !same_subject(subject, header) || rank < newest {
            AnswerChoice::Skip
        } else if rank == newest {
            AnswerChoice::Tie
        } else {
            AnswerChoice::Judge
        }
    }
}

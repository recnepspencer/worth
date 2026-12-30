//! Completed check evidence and its severity for aggregation.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    #[must_use]
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum Verdict<P, R> {
        Proved(P),
        Refuted(R),
        Undecided(R),
        NotApplicable,
    }

    /// Worst last. The default never claims that a check succeeded.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    #[cfg_attr(not(verus_keep_ghost), derive(Default, Ord, PartialOrd))]
    pub enum CheckVerdict {
        NotApplicable,
        Pass,
        #[cfg_attr(not(verus_keep_ghost), default)]
        NotRun,
        Stopped,
        Undecided,
        Fail,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    spec fn only_proved_can_pass<P, R>(verdict: Option<&Verdict<P, R>>, answer: CheckVerdict) -> bool {
        answer == CheckVerdict::Pass <==> (verdict matches Some(v) && *v is Proved)
    }

    pub open spec fn severity(v: CheckVerdict) -> nat {
        match v {
            CheckVerdict::NotApplicable => 0,
            CheckVerdict::Pass => 1,
            CheckVerdict::NotRun => 2,
            CheckVerdict::Stopped => 3,
            CheckVerdict::Undecided => 4,
            CheckVerdict::Fail => 5,
        }
    }
}

verus_fn! {
    fn check<P: Sized, R: Sized>(verdict: Option<&Verdict<P, R>>) -> (answer: CheckVerdict);
    ensures {
        only_proved_can_pass(verdict, answer),
        verdict is None ==> answer == CheckVerdict::NotRun,
        verdict matches Some(v) ==> {
            &&& (*v is Refuted ==> answer == CheckVerdict::Fail)
            &&& (*v is Undecided ==> answer == CheckVerdict::Undecided)
            &&& (*v is NotApplicable ==> answer == CheckVerdict::NotApplicable)
        },
    }
    body {
        match verdict {
            Some(Verdict::Proved(_)) => CheckVerdict::Pass,
            Some(Verdict::Refuted(_)) => CheckVerdict::Fail,
            Some(Verdict::Undecided(_)) => CheckVerdict::Undecided,
            Some(Verdict::NotApplicable) => CheckVerdict::NotApplicable,
            None => CheckVerdict::NotRun,
        }
    }
}

verus_fn! {
    /// An empty set of checks proves nothing: none of them ran.
    fn concluded(worst: Option<CheckVerdict>) -> (answer: CheckVerdict);
    ensures {
        worst is None ==> answer == CheckVerdict::NotRun,
        worst matches Some(v) ==> answer == v,
    }
    body {
        match worst {
            Some(verdict) => verdict,
            None => CheckVerdict::NotRun,
        }
    }
}

impl CheckVerdict {
    #[cfg(not(verus_keep_ghost))]
    pub fn from_verdict<P, R>(verdict: &Verdict<P, R>) -> Self {
        check(Some(verdict))
    }

    /// A withheld answer supplies no evidence.
    #[cfg(not(verus_keep_ghost))]
    pub fn from_disclosed<P, R>(verdict: Option<&Verdict<P, R>>) -> Self {
        check(verdict)
    }

    /// The worst of several checks. No checks at all have not run, while
    /// checks that all do not apply conclude `NotApplicable`.
    #[cfg(not(verus_keep_ghost))]
    #[must_use]
    pub fn worst_of(verdicts: impl IntoIterator<Item = Self>) -> Self {
        concluded(verdicts.into_iter().reduce(Self::worst))
    }

    verus_fn! {
        #[must_use]
        pub fn worst(self, other: CheckVerdict) -> (answer: CheckVerdict);
        ensures {
            answer == self || answer == other,
            severity(answer) >= severity(self),
            severity(answer) >= severity(other),
            answer == CheckVerdict::Pass ==> severity(self) <= 1 && severity(other) <= 1,
        }
        body {
            use CheckVerdict::{Fail, NotApplicable, NotRun, Pass, Stopped, Undecided};
            match (self, other) {
                (Fail, _) | (_, Fail) => Fail,
                (Undecided, _) | (_, Undecided) => Undecided,
                (Stopped, _) | (_, Stopped) => Stopped,
                (NotRun, _) | (_, NotRun) => NotRun,
                (Pass, _) | (_, Pass) => Pass,
                (NotApplicable, NotApplicable) => NotApplicable,
            }
        }
    }
}

//! The closed application journal namespace and its current owner admission.

use worth_store_ordered_journal::facade::PHYSICAL_ROOT_PINS;
use worth_store_ordered_journal::facade::{
    OrderedJournalRegistry, GLOBAL_RELATIONAL_CANONICAL_COMMITS, RELATIONAL_BRANCH_TRANSITIONS,
    RELATIONAL_CANONICAL_COMMITS,
};

pub(crate) const GLOBAL_REACHABILITY_JOURNAL: &str = "home.global-reachability";
pub(crate) const HOME_ANCHOR: &str = "home";
pub(crate) const CHECKPOINT_ANCHOR: &str = "home.checkpoint";
pub(crate) const RELATIONAL_INITIAL_INPUTS_ANCHOR: &str = "relational.initial-inputs";

#[derive(Clone, Copy)]
pub(crate) enum HomeJournalAdmission {
    Native,
    GlobalNative,
    GlobalReachability,
    Signal,
    World,
    Transition,
    QueryObligations,
    QueryCorrections,
    QueryDispatch,
    Forks,
    BranchCustody,
    /// Store restores its own durable root pins before serving.
    RootPins,
}

#[derive(Clone, Copy)]
pub(crate) struct HomeJournal {
    pub(crate) name: &'static str,
    pub(crate) admission: HomeJournalAdmission,
}

pub(crate) const HOME_JOURNALS: [HomeJournal; 16] = [
    HomeJournal {
        name: "home.transitions",
        admission: HomeJournalAdmission::Transition,
    },
    HomeJournal {
        name: RELATIONAL_CANONICAL_COMMITS,
        admission: HomeJournalAdmission::Native,
    },
    HomeJournal {
        name: GLOBAL_RELATIONAL_CANONICAL_COMMITS,
        admission: HomeJournalAdmission::GlobalNative,
    },
    HomeJournal {
        name: GLOBAL_REACHABILITY_JOURNAL,
        admission: HomeJournalAdmission::GlobalReachability,
    },
    HomeJournal {
        name: RELATIONAL_BRANCH_TRANSITIONS,
        admission: HomeJournalAdmission::Native,
    },
    HomeJournal {
        name: "world.occurrences",
        admission: HomeJournalAdmission::World,
    },
    HomeJournal {
        name: "world.branches",
        admission: HomeJournalAdmission::World,
    },
    HomeJournal {
        name: "world.custody",
        admission: HomeJournalAdmission::World,
    },
    HomeJournal {
        name: "signal.definitions",
        admission: HomeJournalAdmission::Signal,
    },
    HomeJournal {
        name: "signal.advances",
        admission: HomeJournalAdmission::Signal,
    },
    HomeJournal {
        name: "query.obligations",
        admission: HomeJournalAdmission::QueryObligations,
    },
    HomeJournal {
        name: "query.dispatch",
        admission: HomeJournalAdmission::QueryDispatch,
    },
    HomeJournal {
        name: "query.corrections",
        admission: HomeJournalAdmission::QueryCorrections,
    },
    HomeJournal {
        name: crate::home_forks::HOME_FORKS_JOURNAL,
        admission: HomeJournalAdmission::Forks,
    },
    HomeJournal {
        name: crate::home_branch_custody::HOME_BRANCH_CUSTODY_JOURNAL,
        admission: HomeJournalAdmission::BranchCustody,
    },
    HomeJournal {
        name: PHYSICAL_ROOT_PINS,
        admission: HomeJournalAdmission::RootPins,
    },
];

pub(crate) fn registry() -> OrderedJournalRegistry {
    OrderedJournalRegistry::declare(
        4,
        &HOME_JOURNALS.map(|journal| journal.name),
        &[
            HOME_ANCHOR,
            CHECKPOINT_ANCHOR,
            RELATIONAL_INITIAL_INPUTS_ANCHOR,
            worth_store_relational::GLOBAL_RELATIONAL_CHECKPOINT_ANCHOR,
        ],
    )
    .expect("the application registry declares unique disjoint names")
}

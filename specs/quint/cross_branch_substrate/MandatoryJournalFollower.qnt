// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/publication/staging/flush.rs:217-232 sha256:374f915fc1824ef1d0219863db7293b460f3ce311b0b1d24e905ff2ea72b1c86
// proof-mirror: workspaces/worth-store/crates/worth-store/src/physical_runtime/ordered_journal/publication/staging/flush/mandatory.rs:18-61 sha256:21e2e997303199e3faa40981abde1b338c035b5faed4f3ffaf54b67bbbc57776
// proof-mirror: workspaces/worth-store/crates/worth-store-application/src/world_section/publication.rs:62-70 sha256:c1e5f49b89a9ab1fdc115131feff0cf48d299cdd237f66a47a1dd5d2371281bd
// proof-mirror: workspaces/worth-store/crates/worth-store-application/src/world_section/publication.rs:240-266 sha256:e770b8627d8f185cb74edb8e87d2200f4283e1ad47fdce53694846757306b676
module MandatoryJournalFollower {
  const ALLOW_LEAD_ONLY: bool

  type Admission = Working | StageFull | BatchTooLarge | CallbackRefused
  type Store = { lead: int, follower: int }
  type Attempt = { admission: Admission, accepted: bool }
  var store: Store
  var attempt: Attempt

  action init = all {
    store' = { lead: 0, follower: 0 },
    attempt' = { admission: Working, accepted: true },
  }

  action publish(admission: Admission): bool = {
    val fit = admission == Working
    val leadOnly = ALLOW_LEAD_ONLY and admission == BatchTooLarge
    all {
      store' = {
        lead: store.lead + (if (fit or leadOnly) 1 else 0),
        follower: store.follower + (if (fit) 1 else 0),
      },
      attempt' = { admission: admission, accepted: fit or leadOnly },
    }
  }

  action step = {
    nondet admission = Set(Working, StageFull, BatchTooLarge, CallbackRefused).oneOf()
    publish(admission)
  }

  val FollowerRefusalAbortsLead = all {
    store.lead == store.follower,
    attempt.accepted == (attempt.admission == Working),
  }
}

module CheckedMandatoryJournalFollower {
  import MandatoryJournalFollower(ALLOW_LEAD_ONLY = false).*
}

module DeclinesMandatoryFollower {
  import MandatoryJournalFollower(ALLOW_LEAD_ONLY = true).*
}

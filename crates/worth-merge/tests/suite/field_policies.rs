//! Every merge policy over seeded fields, with bases that must agree.
use std::collections::BTreeSet;
use worth_merge::SignedDelta;
use worth_merge::{
    check_all_bases_agree, reconcile_field, ComparatorVerdict, ConcurrentRule, CounterEvent,
    CustomPolicyLaws, FieldOutcome, FieldPresence, FieldSides, LwwWrite, MergePolicy, SetEntry,
    TagPresence, Versions,
};

pub struct Seed(pub u64);

impl Seed {
    pub fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % limit
    }

    pub fn coin(&mut self) -> bool {
        self.below(2) == 0
    }

    pub fn small(&mut self) -> i64 {
        self.below(9) as i64 - 4
    }

    pub fn image(&mut self) -> Option<Vec<u8>> {
        (self.below(4) != 0).then(|| vec![self.below(2) as u8; 1 + self.below(2) as usize])
    }

    pub fn verdict(&mut self) -> ComparatorVerdict {
        match self.below(3) {
            0 => ComparatorVerdict::Target,
            1 => ComparatorVerdict::Source,
            _ => ComparatorVerdict::Conflict,
        }
    }

    fn sides(&mut self) -> FieldSides {
        let (mut target_events, mut source_events) = (Vec::new(), Vec::new());
        for event in 0..self.below(6) {
            let weight = SignedDelta::from_i64(self.small());
            let listed = CounterEvent { event, weight };
            match self.below(4) {
                0 => target_events.push(listed),
                1 => source_events.push(listed),
                _ => {
                    target_events.push(listed);
                    let other = SignedDelta::from_i64(self.small());
                    let forged = self.below(12) == 0;
                    let weight = if forged { other } else { weight };
                    source_events.push(CounterEvent { event, weight });
                }
            }
        }
        if self.below(16) == 0 {
            target_events.reverse();
        }
        let tags = (0..self.below(4)).map(|tag| TagPresence {
            tag,
            base: self.coin(),
            target: self.coin(),
            source: self.coin(),
        });
        let tags = tags.collect();
        FieldSides {
            base: self.image(),
            target: self.image(),
            source: self.image(),
            base_count: SignedDelta::from_i64(self.small()),
            target_events,
            source_events,
            minimum: SignedDelta::from_i64(-6),
            maximum: SignedDelta::from_i64(6),
            tags,
            verdict: self.verdict(),
            exchanged_verdict: self.verdict(),
            writes: self.versions(Self::write),
            presence: self.versions(Self::presence),
            entries: self.versions(Self::entries),
        }
    }

    /// A part at the base, and on each side either the base's or a fresh one.
    fn versions<T: Clone>(&mut self, mut draw: impl FnMut(&mut Self) -> T) -> Versions<T> {
        let base = draw(self);
        let mut side = |seed: &mut Self| match seed.coin() {
            true => base.clone(),
            false => draw(seed),
        };
        Versions {
            target: side(self),
            source: side(self),
            base,
        }
    }

    fn write(&mut self) -> LwwWrite {
        LwwWrite {
            stamp: self.below(3),
            rank: self.below(2),
            value: self.image().unwrap_or_default(),
        }
    }

    fn presence(&mut self) -> FieldPresence {
        match self.image() {
            None if self.coin() => FieldPresence::Clear,
            None => FieldPresence::Absent,
            Some(bytes) => FieldPresence::Present(bytes),
        }
    }

    /// Ascending adds, now and then listed out of order.
    fn entries(&mut self) -> Vec<SetEntry> {
        let mut entries: Vec<_> = (0..self.below(4))
            .map(|_| SetEntry {
                member: self.below(3),
                tag: 0,
            })
            .collect();
        entries.sort_by_key(|entry| entry.member);
        entries.dedup();
        if self.below(12) == 0 {
            entries.reverse();
        }
        entries
    }
}

pub const POLICIES: [(&str, MergePolicy); 11] = [
    ("fail_on_conflict", MergePolicy::FailOnConflict),
    ("monotonic_counter", MergePolicy::MonotonicCounter),
    ("last_writer_wins", MergePolicy::LastWriterWins),
    ("prefer_richer", MergePolicy::PreferRicher),
    ("additive_set", MergePolicy::AdditiveSet),
    ("union_only", MergePolicy::UnionOnlySet),
    (
        "set_conflict",
        MergePolicy::TombstonedSet(ConcurrentRule::Conflict),
    ),
    (
        "set_add_wins",
        MergePolicy::TombstonedSet(ConcurrentRule::AddWins),
    ),
    (
        "set_remove_wins",
        MergePolicy::TombstonedSet(ConcurrentRule::RemoveWins),
    ),
    (
        "custom_symmetric",
        MergePolicy::Custom(CustomPolicyLaws::Symmetric),
    ),
    (
        "custom_target_biased",
        MergePolicy::Custom(CustomPolicyLaws::TargetBiased),
    ),
];

/// The name of an outcome's kind.
pub fn outcome(outcome: &FieldOutcome) -> &'static str {
    match outcome {
        FieldOutcome::Target => "target",
        FieldOutcome::Source => "source",
        FieldOutcome::Count(_) => "count",
        FieldOutcome::Members(_) => "members",
        FieldOutcome::Entries(_) => "entries",
        FieldOutcome::BothModified => "both_modified",
        FieldOutcome::ConcurrentAddRemove => "concurrent_add_remove",
        FieldOutcome::SetRemovalForbidden => "set_removal_forbidden",
        FieldOutcome::CounterOutOfRange => "counter_out_of_range",
        FieldOutcome::HistoryUnavailable => "history_unavailable",
        FieldOutcome::AsymmetricComparator => "asymmetric_comparator",
    }
}

/// Each line is one field with the outcome of every policy, or the outcomes
/// several bases reached with whether they agree.
#[test]
fn every_policy_reaches_every_outcome_it_declares() {
    let mut seed = Seed(0x9e37_79b9_7f4a_7c15);
    let mut reached = BTreeSet::new();
    for _ in 0..600 {
        let sides = seed.sides();
        let mut outcomes = Vec::new();
        for (name, policy) in POLICIES {
            let decided = reconcile_field(policy, &sides);
            reached.insert((name, outcome(&decided)));
            outcomes.push(decided);
        }

        // The bases of one criss-cross answer one policy each time.
        let bases: Vec<_> = (0..seed.below(4))
            .map(|_| outcomes[seed.below(2) as usize].clone())
            .collect();
        let agree = check_all_bases_agree(&bases);
        reached.insert(("bases", if agree { "agree" } else { "part" }));
    }
    let state = ["target", "source", "both_modified"];
    let expected: Vec<(&str, Vec<&str>)> = vec![
        ("fail_on_conflict", state.to_vec()),
        (
            "monotonic_counter",
            vec!["count", "counter_out_of_range", "history_unavailable"],
        ),
        ("last_writer_wins", vec!["target", "source"]),
        ("prefer_richer", state.to_vec()),
        ("additive_set", vec!["entries", "history_unavailable"]),
        ("union_only", vec!["members", "set_removal_forbidden"]),
        ("set_conflict", vec!["members", "concurrent_add_remove"]),
        ("set_add_wins", vec!["members"]),
        ("set_remove_wins", vec!["members"]),
        (
            "custom_symmetric",
            [&state[..], &["asymmetric_comparator"]].concat(),
        ),
        ("custom_target_biased", state.to_vec()),
        ("bases", vec!["agree", "part"]),
    ];
    let expected: BTreeSet<_> = expected
        .into_iter()
        .flat_map(|(policy, kinds)| kinds.into_iter().map(move |kind| (policy, kind)))
        .collect();
    assert_eq!(reached, expected);
}

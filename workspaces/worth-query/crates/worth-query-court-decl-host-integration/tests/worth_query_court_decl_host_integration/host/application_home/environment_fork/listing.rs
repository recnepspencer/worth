use std::num::NonZeroUsize;

use super::*;
use worth_query_host::facade::storage::LeaseState;

#[test]
fn fork_pages_serialize_the_recorded_outbound_posture_across_reopen() {
    on_each_medium(|world| {
        let expected = [
            ("blocked", OutboundPosture::Blocked, "Blocked"),
            ("captured", OutboundPosture::Captured, "Captured"),
            (
                "override",
                OutboundPosture::LiveOutboundOverride,
                "LiveOutboundOverride",
            ),
        ];
        // Insert out of order so name pagination must follow the catalog's ordering.
        let domains = expected
            .map(|(name, posture, _)| (name, posture))
            .into_iter()
            .rev()
            .map(|(name, posture)| world.sandbox(name, posture).incarnation_domain())
            .collect::<Vec<_>>();
        let world = world.reopened(true);
        let session = world.session();
        let branches = session.branches();
        let limit = NonZeroUsize::new(2).unwrap();
        let first = branches.list_environment_forks(None, limit).unwrap();
        assert_eq!(first.forks().len(), 2);
        assert_eq!(first.next_after(), Some("captured"));
        let last = branches
            .list_environment_forks(first.next_after(), limit)
            .unwrap();
        assert_eq!(last.forks().len(), 1);
        assert_eq!(last.next_after(), None);
        for ((fork, (name, posture, serialized)), domain) in first
            .forks()
            .iter()
            .chain(last.forks())
            .zip(expected)
            .zip(domains.into_iter().rev())
        {
            assert_eq!(fork.name(), name);
            assert_eq!(fork.incarnation_domain(), domain);
            assert_eq!(fork.outbound_posture(), posture);
            assert_eq!(fork.lease_state(), LeaseState::Active);
            let json = serde_json::to_value(fork).unwrap();
            assert_eq!(json["name"], name);
            assert_eq!(json["lease_state"], "Active");
            assert_eq!(json["outbound_posture"], serialized);
            assert_eq!(json["base"], fork.base().to_string());
        }
        assert!(world.spy.contacts().is_empty());
    });
}

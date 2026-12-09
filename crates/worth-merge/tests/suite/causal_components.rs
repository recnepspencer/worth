use worth_merge::selected_in_order;

#[test]
fn selection_matches_reachability_through_every_small_directed_graph() {
    const NODES: usize = 4;
    for edges in 0..(1 << (NODES * (NODES - 1))) {
        let mut bit = 0;
        let mut parents = vec![Vec::new(); NODES];
        let mut reaches = [[false; NODES]; NODES];
        for (node, row) in reaches.iter_mut().enumerate() {
            for (parent, reached) in row.iter_mut().enumerate() {
                *reached = node == parent || edges & (1 << bit) != 0;
                if node != parent {
                    if *reached {
                        parents[node].push(parent);
                    }
                    bit += 1;
                }
            }
        }
        // Independent transitive closure, including a node's path to itself.
        for via in 0..NODES {
            for node in 0..NODES {
                for parent in 0..NODES {
                    reaches[node][parent] |= reaches[node][via] && reaches[via][parent];
                }
            }
        }
        for seeds in 0..(1 << NODES) {
            let changed: Vec<_> = (0..NODES).map(|node| seeds & (1 << node) != 0).collect();
            let selected = selected_in_order(&changed, &parents).expect("an admitted roster");
            let mut ranks = [None; NODES];
            for (rank, &node) in selected.iter().enumerate() {
                assert!(ranks[node].replace(rank).is_none());
            }
            for node in 0..NODES {
                assert_eq!(
                    ranks[node].is_some(),
                    (0..NODES).any(|parent| changed[parent] && reaches[node][parent]),
                    "{parents:?}, {changed:?}"
                );
                for &parent in &parents[node] {
                    if let Some(rank) = ranks[node]
                        && let Some(earlier) = ranks[parent]
                        && !reaches[parent][node]
                    {
                        assert!(earlier < rank, "{parents:?}, {changed:?}");
                    }
                }
            }
        }
    }
}

#[test]
fn a_deep_cycle_selects_its_members_without_visiting_an_unaffected_sibling_for_recomputation() {
    for count in [4_000, 40_000] {
        let mut parents: Vec<_> = (1..=count).map(|node| vec![node % count]).collect();
        parents.push(vec![]);
        parents.push(vec![count]);
        let mut changed = vec![false; parents.len()];
        changed[count - 1] = true;
        let selected = selected_in_order(&changed, &parents).expect("an admitted roster");
        assert_eq!(selected.len(), count);
        assert!(selected.iter().all(|&node| node < count));
    }
}

#[test]
fn an_invalid_roster_is_refused() {
    assert_eq!(selected_in_order(&[true], &[vec![1]]), None);
    assert_eq!(selected_in_order(&[true, false], &[vec![]]), None);
    assert_eq!(
        selected_in_order(&[true, false], &[vec![], vec![0]]),
        Some(vec![0, 1])
    );
}

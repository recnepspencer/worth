use super::*;

#[test]
fn ordered_searches_charge_the_comparisons_the_tree_makes() {
    fn exercise(size: u64) -> (u64, u64) {
        let mut map = CountedMap::default();
        for key in (0..size).rev() {
            map.get_or_insert_with(key * 2, || key);
        }
        let insertion_steps = map.examined();
        let mut prefix = Vec::new();
        assert!(!map.any_at_or_below(20, |value| {
            prefix.push(*value);
            false
        }));
        assert_eq!(prefix, (0..=10).collect::<Vec<_>>());
        assert_eq!(map.first_in(11..=21), Some(12));
        assert_eq!(map.first_in(11..12), None);
        assert_eq!(map.keys_in(11..=21), vec![12, 14, 16, 18, 20]);
        assert_eq!(map.keys_in(11..12), Vec::<u64>::new());
        let before = map.examined();
        assert_eq!(map.get(&(size * 2 - 2)), Some(&(size - 1)));
        (insertion_steps / size, map.examined() - before)
    }

    let small = exercise(100);
    let large = exercise(1_000);
    assert!(large.0 > 1 && large.0 < small.0 * 4);
    assert!(large.1 > 1 && large.1 < small.1 * 4);
}

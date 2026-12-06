use std::collections::{BTreeMap, BTreeSet};
use std::mem::size_of;
use worth_query_decl::facade::MemoFootprint;
use worth_query_host::facade::MemoFootprint as Footprint;

#[derive(MemoFootprint)]
struct Summary<T> {
    title: String,
    sections: Vec<Option<Section<T>>>,
}

#[derive(MemoFootprint)]
struct Section<T>(T, String);

#[derive(worth_query_host::facade::MemoFootprint)]
enum Answer<T>
where
    T: Clone,
{
    Named { value: Box<T>, count: u32 },
    Tuple(T, String),
    Empty,
}

#[derive(MemoFootprint)]
struct Empty;

#[test]
fn owned_backing_excludes_inline_fields_and_includes_reserved_capacity() {
    let mut sections = Vec::with_capacity(7);
    let value = Section(String::with_capacity(17), String::with_capacity(23));
    let title = String::with_capacity(51);
    let expected = title.capacity()
        + sections.capacity() * size_of::<Option<Section<String>>>()
        + value.0.capacity()
        + value.1.capacity();
    sections.extend([Some(value), None]);
    assert_eq!(Summary { title, sections }.owned_retained_bytes(), expected);
    assert_eq!(Empty.owned_retained_bytes(), 0);
}

#[test]
fn only_the_active_enum_variant_contributes_backing() {
    let value = Box::new(String::with_capacity(19));
    let expected = size_of::<String>() + value.capacity();
    assert_eq!(
        Answer::Named { value, count: 8 }.owned_retained_bytes(),
        expected
    );
    let label = String::with_capacity(35);
    let expected = label.capacity();
    assert_eq!(Answer::Tuple(false, label).owned_retained_bytes(), expected);
    assert_eq!(Answer::<bool>::Empty.owned_retained_bytes(), 0);
}

#[test]
fn ordered_collections_charge_node_space_and_nested_backing() {
    let mut key = String::with_capacity(30);
    key.push('a');
    let mut values = Vec::with_capacity(4);
    values.push(Some(String::with_capacity(37)));
    let mut member = String::with_capacity(41);
    member.push('b');
    let map = BTreeMap::from([(key, values)]);
    let set = BTreeSet::from([member]);
    let (key, values) = map.first_key_value().unwrap();
    let word = size_of::<usize>();
    let internal_node_overhead = 13 * word + (2 * size_of::<u16>()).next_multiple_of(word);
    let expected = 2 * internal_node_overhead
        + 11 * (2 * size_of::<String>() + size_of::<Vec<Option<String>>>())
        + key.capacity()
        + values.capacity() * size_of::<Option<String>>()
        + values[0].as_ref().unwrap().capacity()
        + set.first().unwrap().capacity();
    assert_eq!((map, set, 'x', ()).owned_retained_bytes(), expected);
}

//! A settled reader whose inputs a reopened home cannot load keeps its
//! output. It is settled again, and the fault reported, only when something
//! it read has changed.
use super::*;

/// A value no other row holds, so its page can be found and damaged.
const MARK: i64 = 0x4355_5252_454e_4359;

/// A link's total is the total before it and its own value, at most ten.
fn capped(catch: bool) -> Schema {
    capped_as(catch, |total| total)
}

/// [`capped`], with its total declared as `declared` leaves it.
fn capped_as(catch: bool, declared: fn(DerivedDecl) -> DerivedDecl) -> Schema {
    let builder = Schema::builder()
        .table(CHAIN)
        .table(LINKED.owner)
        .policy(LINKED.inherited(RebacPolicy::new()));
    LINKED
        .declare(builder)
        .aspect(AspectDecl::field(VALUE, CHAIN, FieldPolicy::Open))
        .aspect(AspectDecl::field(PREVIOUS, CHAIN, FieldPolicy::Open))
        .aspect(AspectDecl::field(TOTAL, CHAIN, FieldPolicy::Open))
        .derived(declared(DerivedDecl::tracked(TOTAL, move |r, id| {
            let value = int_of(r.get(id, VALUE)?.as_deref());
            let prior = match r.follow(id, PREVIOUS, 0)? {
                Some(parent) => match r.produced(parent, TOTAL) {
                    Ok(Some(fields)) => int_of(Some(&fields)),
                    Ok(_) => 0,
                    Err(_) if catch => 0,
                    Err(stop) => return Err(stop.into()),
                },
                None => 0,
            };
            Ok(DerivedOutput::Inline(int(prior + value.min(10))))
        })))
        .build()
        .unwrap()
}

/// Closes `home` and opens it again with the leaf holding `marked`, whose
/// value is [`MARK`], damaged and the one holding `intact` whole.
fn reopened_without(
    home: Home,
    (disk, schema): (&RamDisk, Schema),
    (intact, marked): (EntityId, EntityId),
) -> (Home, worth_store::Error) {
    home.checkpoint().unwrap();
    drop(home);
    let file = "pages/slots.dat";
    let pages = disk.contents(file).unwrap();
    pages
        .windows(8)
        .enumerate()
        .filter(|(_, w)| *w == MARK.to_le_bytes())
        .find_map(|(at, _)| {
            assert!(disk.corrupt(file, at, &[pages[at] ^ 1]));
            if let Ok((candidate, _)) = Home::open(
                worth_store::RamMedia::new(disk),
                schema.clone(),
                super::super::fixture::config(&clock()),
            ) && let Err(Error::Store(fault)) = candidate.act(MAIN, |tx| {
                tx.get(intact, VALUE)?;
                tx.get(marked, VALUE)
            }) {
                return Some((candidate, fault));
            }
            assert!(disk.corrupt(file, at, &[pages[at]]));
            None
        })
        .expect("damaged the leaf")
}

fn damaged_chain(catch: bool) -> (Home, EntityId, EntityId, worth_store::Error) {
    let (disk, schema) = (RamDisk::new(), capped(catch));
    let home = open(&disk, schema.clone(), &clock());
    let ((healthy, reader, source), _) = home
        .act(MAIN, |tx| {
            // The source belongs to a different leaf from both readers.
            let mut rows = (0..160)
                .map(|_| LINKED.create(tx, 0, SCOPE))
                .collect::<Result<Vec<_>, _>>()?;
            rows.sort();
            let (healthy, reader, middle, source) = (rows[0], rows[1], rows[2], rows[100]);
            for row in rows {
                tx.put(row, VALUE, int(0))?;
            }
            tx.put(source, VALUE, int(MARK))?;
            tx.put(middle, PREVIOUS, vec![Value::Entity(source)])?;
            tx.put(reader, PREVIOUS, vec![Value::Entity(middle)])?;
            Ok((healthy, reader, source))
        })
        .unwrap();
    // The two readers' own inputs stay intact, as do the settled outputs.
    let (home, fault) = reopened_without(home, (&disk, schema), (reader, source));
    let (_, receipt) = home.act(MAIN, |tx| tx.put(healthy, VALUE, int(7))).unwrap();
    assert_eq!(receipt.derived().evaluated, 1);
    assert_eq!(total(&home, healthy), 7);
    (home, healthy, reader, fault)
}

#[test]
fn a_faulted_input_defers_its_transitive_readers_but_not_independent_edits() {
    let (home, _, reader, _) = damaged_chain(false);
    let edit = home.act(MAIN, |tx| tx.put(reader, VALUE, int(2)));
    assert!(matches!(edit, Err(Error::Store(_))), "{edit:?}");
    assert_eq!(total(&home, reader), 10);
}

fn link_to_deferred_reader(catch: bool) {
    let (home, healthy, reader, fault) = damaged_chain(catch);
    let edit = home.act(MAIN, |tx| {
        tx.put(healthy, PREVIOUS, vec![Value::Entity(reader)])
    });
    assert!(
        matches!(&edit, Err(Error::Store(error)) if *error == fault),
        "{edit:?}"
    );
    assert!(home
        .act(MAIN, |tx| tx.get(healthy, PREVIOUS))
        .unwrap()
        .0
        .is_none());
    assert_eq!(total(&home, healthy), 7);
}

#[test]
fn a_new_link_to_a_deferred_reader_reports_the_original_page_fault() {
    link_to_deferred_reader(false);
}

#[test]
fn catching_a_deferred_output_read_cannot_commit_a_fallback() {
    link_to_deferred_reader(true);
}

#[test]
fn an_equal_output_leaves_its_unloadable_reader_asleep() {
    equal_output_beside_an_unloadable_reader(capped(false));
}

#[test]
fn an_equal_output_settled_in_stages_leaves_its_unloadable_reader_asleep() {
    let staged = capped_as(false, DerivedDecl::reads_authored_indexes);
    equal_output_beside_an_unloadable_reader(staged);
}

fn equal_output_beside_an_unloadable_reader(schema: Schema) {
    let disk = RamDisk::new();
    let home = open(&disk, schema.clone(), &clock());
    let ((input, reader), _) = home
        .act(MAIN, |tx| {
            let mut rows = (0..160)
                .map(|_| LINKED.create(tx, 0, SCOPE))
                .collect::<Result<Vec<_>, _>>()?;
            rows.sort();
            let (input, reader) = (rows[0], rows[100]);
            for row in rows {
                tx.put(row, VALUE, int(0))?;
            }
            tx.put(input, VALUE, int(11))?;
            tx.put(reader, VALUE, int(MARK))?;
            tx.put(reader, PREVIOUS, vec![Value::Entity(input)])?;
            Ok((input, reader))
        })
        .unwrap();
    let (home, fault) = reopened_without(home, (&disk, schema), (input, reader));
    let (_, receipt) = home.act(MAIN, |tx| tx.put(input, VALUE, int(12))).unwrap();
    assert_eq!(receipt.derived().evaluated, 1, "the input's own total");
    assert_eq!(total(&home, input), 10);
    let changed = home.act(MAIN, |tx| tx.put(input, VALUE, int(3)));
    assert!(
        matches!(&changed, Err(Error::Store(error)) if *error == fault),
        "{changed:?}"
    );
    assert_eq!(total(&home, input), 10);
}

//! Cold reopen: a graph rebuilt from the same declarations and hydrated
//! from another's settled parts starts clean, evaluating nothing, and then
//! invalidates exactly as the exporting graph would on every later commit.
//! Parts that contradict themselves, the graph or its rows are refused
//! with nothing changed.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use worth_signal::{Batch, Error, Graph, NodeId, SettledParts, SettledRead};

use crate::{over_cells, serial, stamp, CellGraph, Table};

mod extension;

/// An input `price`, `name` reading row 1, `whole` reading
/// all of row 2, `band` scanning rows 10 to 19, and `total` reading the
/// three. `runs` counts every derived evaluation.
struct Shop {
    graph: CellGraph,
    rows: Table,
    price: NodeId,
    name: NodeId,
    band: NodeId,
    total: NodeId,
    runs: Arc<AtomicU64>,
}

impl Shop {
    /// Declares the shop over `graph`, whose source starts from `rows`.
    fn declare(
        mut graph: CellGraph,
        rows: worth_ptree::PTree<u64, crate::Cell, worth_ptree::CountAndMaxStamp>,
    ) -> Self {
        let rows = Table::over(&mut graph, rows);
        let source = rows.source;
        let runs = Arc::new(AtomicU64::new(0));
        let price = graph.add_input(3).expect("price");
        let count = |runs: &Arc<AtomicU64>| {
            let runs = Arc::clone(runs);
            move || runs.fetch_add(1, Ordering::Relaxed)
        };
        let tick = count(&runs);
        let name = graph
            .add(over_cells(move |reads| {
                tick();
                Ok(reads.row(source, &1)?.map_or(-1, |row| row.value))
            }))
            .expect("name");
        let tick = count(&runs);
        let whole = graph
            .add(over_cells(move |reads| {
                tick();
                Ok(reads.row(source, &2)?.map_or(-1, |row| row.value))
            }))
            .expect("whole");
        let tick = count(&runs);
        let band = graph
            .add(over_cells(move |reads| {
                tick();
                let mut sum = 0;
                reads.scan(source, &10..=&19, |_, row| sum += row.value)?;
                Ok(sum)
            }))
            .expect("band");
        let tick = count(&runs);
        let total = graph
            .add(over_cells(move |reads| {
                tick();
                Ok(reads.get(name)? + reads.get(whole)? + reads.get(band)? * reads.get(price)?)
            }))
            .expect("total");
        Self {
            graph,
            rows,
            price,
            name,
            band,
            total,
            runs,
        }
    }

    fn runs(&self) -> u64 {
        self.runs.swap(0, Ordering::Relaxed)
    }

    /// Commits `edit` at `seq` and settles; how many evaluations it took.
    fn commit(
        &mut self,
        seq: u64,
        edit: impl FnOnce(&mut Self, &mut Batch<u64, i64, crate::Cell>),
    ) -> u64 {
        let mut batch = Batch::new();
        edit(self, &mut batch);
        self.graph.commit(stamp(seq), batch).expect("commit");
        self.graph.settle_eager(&serial()).expect("settle");
        self.runs()
    }

    fn values(&self) -> Vec<Option<i64>> {
        [self.name, self.band, self.total]
            .iter()
            .map(|node| self.graph.peek(*node).expect("node").copied())
            .collect()
    }
}

/// A settled shop over 30 rows, at revision 2.
fn exporting() -> Shop {
    let mut shop = Shop::declare(
        CellGraph::new(),
        worth_ptree::PTree::new(worth_ptree::HeapNodeStore::new()),
    );
    for key in 0..30 {
        shop.rows.put(key, key as i64);
    }
    shop.rows.commit(&mut shop.graph, 1).expect("rows");
    shop.commit(2, |shop, batch| {
        batch.set(shop.price, 4);
    });
    shop
}

/// The same declarations rebuilt over the exporter's rows at `revision`.
fn reopened(from: &Shop, revision: u64) -> Shop {
    let mut graph = CellGraph::new();
    graph
        .commit(stamp(revision), Batch::new())
        .expect("checkpoint");
    Shop::declare(graph, from.rows.rows.clone())
}

#[test]
fn range_bounds_are_shared_through_export_and_hydration() {
    let shop = exporting();
    let bounds = |shop: &Shop| {
        shop.graph
            .recorded_reads(shop.band)
            .unwrap()
            .find_map(|read| match read {
                SettledRead::Range { keys, .. } => Some(keys),
                SettledRead::Node { .. } | SettledRead::Row { .. } | SettledRead::Region { .. } => {
                    None
                }
            })
            .unwrap()
    };
    let keys = bounds(&shop);
    let mut cold = reopened(&shop, 2);
    cold.graph
        .hydrate_settled(shop.graph.export_settled())
        .unwrap();
    assert!(Arc::ptr_eq(&keys, &bounds(&cold)));
}

#[test]
fn a_hydrated_reopen_evaluates_nothing_until_a_read_changes() {
    let mut live = exporting();
    let parts = live.graph.export_settled();
    assert_eq!((parts.revision, parts.nodes.len()), (stamp(2), 5));
    let mut cold = reopened(&live, 2);
    cold.graph.hydrate_settled(parts).expect("hydrate");
    let report = cold.graph.settle_eager(&serial()).expect("settle");
    assert_eq!((report.evaluated(), cold.runs()), (0, 0));
    assert_eq!(cold.values(), live.values());
    assert_eq!(cold.graph.peek(cold.price).expect("price"), Some(&4));

    // Each commit runs on both graphs; the reopened one recomputes exactly
    // what the live one does.
    type Edit = fn(&mut Shop, &mut Batch<u64, i64, crate::Cell>);
    let steps: [(Edit, u64); 6] = [
        (|shop, batch| shop.rows.put(25, 1).stage(batch, 3), 0),
        (|shop, batch| shop.rows.put(30, 1).stage(batch, 4), 0),
        (|shop, batch| shop.rows.put(1, 9).stage(batch, 5), 2),
        (|shop, batch| shop.rows.put(15, 70).stage(batch, 6), 2),
        (|shop, batch| shop.rows.remove(2).stage(batch, 7), 2),
        (
            |shop, batch| {
                batch.set(shop.price, 5);
            },
            1,
        ),
    ];
    for (at, (edit, runs)) in steps.into_iter().enumerate() {
        let seq = at as u64 + 3;
        assert_eq!(live.commit(seq, edit), runs, "live, commit {seq}");
        assert_eq!(cold.commit(seq, edit), runs, "reopened, commit {seq}");
        assert_eq!(cold.values(), live.values(), "commit {seq}");
    }
}

#[test]
fn export_leaves_out_nodes_not_up_to_date_and_everything_reading_them() {
    let mut shop = exporting();
    shop.rows
        .put(15, 1)
        .commit(&mut shop.graph, 3)
        .expect("rows");
    let exported: Vec<NodeId> = shop
        .graph
        .export_settled()
        .nodes
        .iter()
        .map(|node| node.node)
        .collect();
    assert_eq!(exported.len(), 3);
    assert!(exported.contains(&shop.price) && exported.contains(&shop.name));
    assert!(!exported.contains(&shop.band) && !exported.contains(&shop.total));
}

#[test]
fn malformed_parts_are_refused_with_nothing_changed() {
    let live = exporting();
    let parts = live.graph.export_settled();
    let at = |node: NodeId| {
        parts
            .nodes
            .iter()
            .position(|settled| settled.node == node)
            .expect("node")
    };
    let (price, name, band, total) = (at(live.price), at(live.name), at(live.band), at(live.total));
    let stranger = {
        let mut other: Graph<u64, i64> = Graph::new();
        (0..9)
            .map(|_| other.add_input(0).expect("input"))
            .last()
            .expect("ninth")
    };
    let elsewhere = {
        let mut other = CellGraph::new();
        let _ = Table::new(&mut other);
        Table::new(&mut other).source
    };
    let invalid = |node: NodeId| Error::InvalidSettled { node };
    let mut unhydrated = reopened(&live, 2);
    unhydrated.graph.settle_eager(&serial()).expect("settle");
    type Corrupt = Box<dyn Fn(&mut SettledParts<u64, i64>)>;
    let cases: Vec<(Corrupt, Error)> = vec![
        (
            Box::new(|p| p.revision = stamp(1)),
            Error::StaleStamp {
                current: stamp(2),
                presented: stamp(1),
            },
        ),
        (
            Box::new(move |p| p.nodes.push(p.nodes[name].clone())),
            invalid(live.name),
        ),
        (
            Box::new(move |p| p.nodes[name].changed = stamp(3)),
            invalid(live.name),
        ),
        (
            Box::new(move |p| p.nodes[name].changed = stamp(1)),
            invalid(live.name),
        ),
        (
            Box::new(move |p| p.nodes[price].reads = p.nodes[name].reads.clone()),
            invalid(live.price),
        ),
        (
            Box::new(move |p| {
                p.nodes.remove(price);
            }),
            invalid(live.total),
        ),
        (
            Box::new(move |p| {
                p.nodes[price].changed = stamp(1);
                p.nodes[price].changed_beyond_tolerance = stamp(1);
            }),
            invalid(live.total),
        ),
        (
            Box::new(move |p| p.nodes[name].node = stranger),
            Error::UnknownNode { node: stranger },
        ),
        (
            Box::new(move |p| {
                reads(p, name, |read| {
                    if let SettledRead::Row { seen, .. } = read {
                        *seen = None
                    }
                })
            }),
            invalid(live.name),
        ),
        (
            Box::new(move |p| {
                reads(p, band, |read| {
                    if let SettledRead::Range { count, .. } = read {
                        *count += 1
                    }
                })
            }),
            invalid(live.band),
        ),
        (
            Box::new(move |p| {
                reads(p, band, |read| {
                    if let SettledRead::Range { source, .. } = read {
                        *source = elsewhere
                    }
                })
            }),
            Error::UnknownSource { source: elsewhere },
        ),
        (
            Box::new(move |p| {
                reads(p, total, |read| {
                    if let SettledRead::Node { seen, .. } = read {
                        *seen = stamp(1)
                    }
                })
            }),
            invalid(live.total),
        ),
    ];
    for (corrupt, refusal) in cases {
        let mut cold = reopened(&live, 2);
        let before = cold.graph.export_settled();
        let mut bad = parts.clone();
        corrupt(&mut bad);
        assert_eq!(
            cold.graph.hydrate_settled(bad),
            Err(worth_signal::StoreFault::Domain(refusal))
        );
        assert_eq!(
            cold.graph.export_settled(),
            before,
            "{refusal:?} left state behind"
        );
        assert_eq!(cold.graph.revision(), stamp(2));
        assert_eq!(
            cold.graph
                .settle_eager(&serial())
                .expect("settle")
                .evaluated(),
            4
        );
        assert_eq!(cold.values(), unhydrated.values());
    }
    // Hydrating twice finds the input read by evaluated nodes.
    let mut cold = reopened(&live, 2);
    cold.graph.hydrate_settled(parts.clone()).expect("hydrate");
    assert_eq!(
        cold.graph.hydrate_settled(parts),
        Err(worth_signal::StoreFault::Domain(invalid(live.price)))
    );
}

/// Applies `change` to every read of node `at` of `parts`.
fn reads(parts: &mut SettledParts<u64, i64>, at: usize, change: impl Fn(&mut SettledRead<u64>)) {
    parts.nodes[at].reads.iter_mut().for_each(change);
}

#[test]
fn parts_over_rows_that_moved_since_are_refused() {
    let live = exporting();
    // Parts claiming to hold at revision 3, over rows a commit at 3 moved.
    let mut parts = live.graph.export_settled();
    parts.revision = stamp(3);
    let moved = |edit: fn(&mut Table)| {
        let mut cold = reopened(&live, 2);
        edit(&mut cold.rows);
        cold.rows.commit(&mut cold.graph, 3).expect("rows");
        cold.graph.hydrate_settled(parts.clone())
    };
    let gone = moved(|rows| {
        rows.remove(1);
    });
    assert_eq!(
        gone,
        Err(worth_signal::StoreFault::Domain(Error::InvalidSettled {
            node: live.name
        }))
    );
    let rescanned = moved(|rows| {
        rows.put(12, 0);
    });
    assert_eq!(
        rescanned,
        Err(worth_signal::StoreFault::Domain(Error::InvalidSettled {
            node: live.band
        }))
    );
    // A row nothing read may have moved.
    assert_eq!(
        moved(|rows| {
            rows.put(27, 0);
        }),
        Ok(())
    );
}

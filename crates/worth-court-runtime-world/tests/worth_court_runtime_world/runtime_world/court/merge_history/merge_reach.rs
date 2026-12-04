//! Live publication over recorded parent edges and an independent ancestry oracle.
use super::*;
use crate::court::ordinary_context::budgets::with_history_capacity;

#[test]
fn a_merge_base_on_the_alternate_parent_skips_long_ordinary_runs() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let court = Court::compile_config(
        true,
        with_history_capacity(6_200, 64 * 1024 * 1024, 8_192, 6_200),
    );
    let root = court.bootstrap();
    let side = publish(&court, &fork(&court, &request, &root, "alternate"), "7");
    let mut head = root;
    let mut retained = Vec::with_capacity(5_700);
    for revision in 0..5_700 {
        if revision == 5_000 {
            head = merge(&court, &head, &side, "8");
        }
        let next = publish(&court, &head, if revision % 2 == 0 { "5" } else { "6" });
        retained.push(head);
        head = next;
    }
    let found = court
        .world
        .branch_port()
        .merge_bases(&request, &head, &side)
        .unwrap();
    assert_eq!(
        found
            .commits()
            .map(|base| base.identity())
            .collect::<Vec<_>>(),
        [side.selected_commit()]
    );
    assert!(
        found.visited() <= 4 * head.commit_generation().ilog2() as usize + 12,
        "walked {}",
        found.visited()
    );
    close(&court, &request, &[&side]);
    drop((found, head, side, retained));
    court.finish();
}

#[test]
fn maximal_bases_match_all_common_ancestors_across_seeded_merge_histories() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    for seed in 0_u64..256 {
        let mut choice = seed;
        let mut next = || {
            choice = choice.wrapping_mul(6364136223846793005).wrapping_add(1);
            (choice >> 32) as usize
        };
        let court = Court::compile();
        let mut graph = vec![court.bootstrap()];
        let mut ancestors = vec![1_u32];
        let mut trace = Trace::new();
        for ordinal in 1..20 {
            let parent = next() % ordinal;
            let alternate = (next() % 2 != 0)
                .then(|| next() % ordinal)
                .filter(|alternate| *alternate != parent);
            let head = fork(
                &court,
                &request,
                &graph[parent],
                &format!("branch-{ordinal}"),
            );
            let commit = match alternate {
                Some(other) => merge(&court, &head, &graph[other], &format!("{}", ordinal + 4)),
                None => head,
            };
            let mut reachable = ancestors[parent] | (1 << ordinal);
            if let Some(other) = alternate {
                reachable |= ancestors[other];
            }
            ancestors.push(reachable);
            graph.push(commit);
            trace.append(parent, alternate);
        }

        for left in 0..graph.len() {
            for right in 0..left {
                let common = ancestors[left] & ancestors[right];
                let older = (0..graph.len())
                    .filter(|&node| common & (1 << node) != 0)
                    .fold(0_u32, |older, node| {
                        older | (ancestors[node] & !(1 << node))
                    });
                let expected = common & !older;
                let found = court
                    .world
                    .branch_port()
                    .merge_bases(&request, &graph[left], &graph[right])
                    .unwrap();
                let actual: Vec<_> = found
                    .commits()
                    .map(|base| {
                        graph
                            .iter()
                            .position(|row| row.selected_commit() == base.identity())
                            .unwrap()
                    })
                    .collect();
                assert_eq!(
                    actual.iter().fold(0_u32, |mask, row| mask | (1 << row)),
                    expected,
                    "seed {seed}, pair {left}/{right}",
                );
                assert_eq!(actual.len(), expected.count_ones() as usize);
                if right + 1 == left || right == 0 {
                    trace.query(left, right, &actual);
                }
            }
        }
        for branch in graph[1..].iter().rev() {
            close(&court, &request, &[branch]);
        }
        drop(graph);
        court.finish();
        trace.write(seed);
    }
}

struct Trace {
    output: Option<(std::path::PathBuf, Vec<String>)>,
}

impl Trace {
    fn new() -> Self {
        Self {
            output: std::env::var_os("WORTH_DST_TRACE_DIR")
                .map(|dir| (dir.into(), vec![Self::row("init", 0, -1, 0, 0, &[])])),
        }
    }

    fn append(&mut self, parent: usize, alternate: Option<usize>) {
        if let Some((_, rows)) = &mut self.output {
            rows.push(Self::row(
                "append",
                parent,
                alternate.map_or(-1, |row| row as i64),
                0,
                0,
                &[],
            ));
        }
    }

    fn query(&mut self, left: usize, right: usize, bases: &[usize]) {
        if let Some((_, rows)) = &mut self.output {
            rows.push(Self::row("query", 0, -1, left, right, bases));
        }
    }

    fn write(self, seed: u64) {
        if let Some((dir, states)) = self.output {
            let states = states.join(",");
            let trace = format!(
                r##"{{"#meta":{{"format":"ITF"}},"vars":["kind","parent","alternate","left","right","bases"],"states":[{states}]}}"##,
            );
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(format!("merged_ancestry_{seed}.itf.json")), trace).unwrap();
        }
    }

    fn row(
        kind: &str,
        parent: usize,
        alternate: i64,
        left: usize,
        right: usize,
        bases: &[usize],
    ) -> String {
        format!(
            r##"{{"kind":"{kind}","parent":{parent},"alternate":{alternate},"left":{left},"right":{right},"bases":{{"#set":{bases:?}}}}}"##,
        )
    }
}

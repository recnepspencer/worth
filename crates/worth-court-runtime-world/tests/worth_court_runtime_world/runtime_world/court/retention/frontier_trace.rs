//! S14b ITF observations of the World publication clock and retained frontier.
use crate::semantic_git_trace_rows::{only, row, settled, write, Held, Took};
use worth_runtime_world::facade::{AsOfTimeDenial, FrontierAtTimeDenial, PublishedFrontier};

pub(super) struct FrontierTrace(Vec<String>);

impl FrontierTrace {
    pub(super) fn new() -> Self {
        Self(vec![row(only("init"), &Held::default())])
    }

    pub(super) fn read(
        &mut self,
        seconds: i64,
        pinned: u64,
        answer: Result<PublishedFrontier, FrontierAtTimeDenial>,
    ) {
        let (reply, sequence) = match answer {
            Ok(frontier) => ("Frontier", frontier.sequence()),
            Err(FrontierAtTimeDenial::AsOf(AsOfTimeDenial::NoFrontierBeforeTime)) => {
                ("NoFrontierBeforeTime", 0)
            }
            Err(FrontierAtTimeDenial::AsOf(AsOfTimeDenial::HistoryUnavailable { sequence })) => {
                ("HistoryUnavailable", sequence)
            }
            other => panic!("an attested time answer: {other:?}"),
        };
        self.0.push(row(
            Took {
                took: "AtTime",
                id: pinned,
                value: seconds,
                ..Took::default()
            },
            &Held {
                reply,
                sample: sequence.try_into().unwrap(),
                ..Held::default()
            },
        ));
    }

    pub(super) fn publish(&mut self, wall: i64) {
        settled(
            &mut self.0,
            Took::edit("main", "other", 0),
            wall,
            &Held::reply("Committed"),
        );
    }

    pub(super) fn reopen(&mut self) {
        self.0.extend(
            ["Crash", "BeginRecover", "ResolveDropped", "Reopen"]
                .map(|step| row(only(step), &Held::default())),
        );
    }

    pub(super) fn write(self, name: &str) {
        write(name, &self.0.iter().map(String::as_str).collect::<Vec<_>>());
    }
}

use worth_query_host::{BranchHead, Error, HistoryStep, Session};
use worth_query_ops::{HeadWire, OpsSessionExt, PinnedSnapshotOpsExt};

#[path = "../ui/draft_group_read.rs"]
mod draft_group_read;

fn review<P: worth_query_decl::WorthProgram>(session: &Session<P>) -> Result<HistoryStep, Error> {
    let shown = session.durable_shown()?;
    let (head, pin) = (shown.head().position(), shown.pin());
    let _page = pin.commit_log(None, 10)?;
    let saved: HeadWire = head.to_wire()?.to_string().parse()?;
    let history = session.history();
    let step = history.undo(&BranchHead::from_wire(saved))?;
    let HistoryStep::Moved {
        head,
        selected: true,
        ..
    } = step
    else {
        return Ok(step);
    };
    match history.redo(&head)? {
        HistoryStep::ChoiceRequired(lines) => {
            let line = *lines.first().unwrap();
            history.redo_line(&head, line)
        }
        other => Ok(other),
    }
}

fn main() {
    let _ = (review::<draft_group_read::Bank>, draft_group_read::inspect);
}

use worth_signal::{AttemptId, CompletionToken, NodeId};

pub fn forge(node: NodeId, attempt: AttemptId) -> CompletionToken {
    CompletionToken {
        node,
        attempt,
        seal: std::sync::Arc::new(()),
    }
}

fn main() {}

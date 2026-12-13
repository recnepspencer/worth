use worth_signal::{AsyncPolicy, Batch, Command, Completion, Graph, Signal};

fn driver(command: Command<u64>) {
    if let Command::Start { node, token, request, .. } = command {
        Batch::<u64,u64>::new().complete(node, token, Completion::Succeeded(request));
    }
}

fn main() -> Result<(), worth_signal::Error> {
    let mut graph = Graph::<u64,u64>::new();
    let price = graph.add_input(1)?;
    graph.add(Signal::request(AsyncPolicy::once(), move |r| Ok(*r.get(price)?)))?;
    let _ = driver;
    Ok(())
}

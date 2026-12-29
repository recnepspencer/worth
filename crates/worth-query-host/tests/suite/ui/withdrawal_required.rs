use worth_query_host::DisplayFrame;
fn install<P>(frame: DisplayFrame<P>) {
    match frame {
        DisplayFrame::Quiet | DisplayFrame::Pending { .. } => (),
        DisplayFrame::Offered(_) => (),
    }
}
fn main() {}

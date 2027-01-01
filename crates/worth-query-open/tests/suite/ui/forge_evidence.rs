mod parts;
use worth_query_host::Plan;
use worth_query_ops::Dispatch;

fn main() {
    let _ = Plan::<parts::Edit> {};
    let _ = Dispatch {};
}

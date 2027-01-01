#[worth_query_host::action(ephemeral, once_per = number, name = "demo.send")]
fn send(_: &mut Draft<'_, App, Send>, number:u64) -> Result<(), Error> { Ok(()) }
fn main() {}

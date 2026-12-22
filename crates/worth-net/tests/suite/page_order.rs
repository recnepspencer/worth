//! Row handles derive from the branch clock and the home's transactions,
//! which hidden commits move, and a peer is never shown them. So neither
//! the place of a row nor its membership in a page may follow them.
use super::bank::*;
use bank_program::{
    Account, BoundedString, Customer, EntityRef, Print, Statement, Statements, Update,
};
use worth_net::*;
use worth_query_host::Run;

/// Enough that handle order would have to agree by chance in every world.
const HIDDEN: std::ops::Range<i64> = 1..9;

fn accounts(w: &World, balances: &[i64]) -> Test<Vec<EntityRef<Account>>> {
    Ok(w.home
        .session(w.author)?
        .act::<Update, _>(Run::Fresh, w.author, None, |d| {
            d.in_scope(SCOPE);
            let owner = d.insert(Customer { number: 1 })?;
            balances
                .iter()
                .map(|&balance| {
                    d.insert(Account {
                        owner,
                        region: 4,
                        balance,
                        note: 9,
                        tax: 42,
                    })
                })
                .collect()
        })?
        .executed()?
        .0)
}

fn hide(w: &World, commits: i64) -> Test {
    for n in 0..commits {
        w.home
            .session(w.author)?
            .act::<Update, _>(Run::Fresh, w.author, None, |d| {
                d.set(w.row, Account::NOTE, 1000 + n)
            })?
            .executed()?;
    }
    Ok(())
}

/// What a board peer receives as rows of one region arrive in several
/// commits, one moves region, and the page overflows its limit of 20.
fn board(server: &Keys, client: &Keys, hidden: i64) -> Test<Vec<Vec<u8>>> {
    let w = World::new()?;
    hide(&w, hidden)?;
    let early = accounts(&w, &[70, 60, 90, 80])?;
    let mut s = w.server(server, client, b"reader")?;
    let (id, mut c, reset) = open(&mut s, server, client, None)?;
    let mut frames = vec![reset];
    c.credit(LIVE, 9)?;
    send(&mut c, &mut s, id)?;
    hide(&w, hidden)?;
    accounts(&w, &[20, 10, 30])?;
    frames.push(read(&mut c, &mut s, id)?);
    let [first, ..] = early.as_slice() else {
        return Err("missing row".into());
    };
    for region in [5, 4, 3] {
        w.home
            .session(w.author)?
            .act::<Update, _>(Run::Fresh, w.author, None, |d| {
                d.set(*first, Account::REGION, region)
            })?
            .executed()?;
        frames.push(read(&mut c, &mut s, id)?);
    }
    hide(&w, hidden)?;
    accounts(&w, &(100..120).collect::<Vec<_>>())?;
    frames.push(read(&mut c, &mut s, id)?);
    w.remove(*first)?;
    frames.push(read(&mut c, &mut s, id)?);
    (frames.iter())
        .map(|frame| Ok(WorthBin::encode(frame)?.to_vec()))
        .collect()
}

#[test]
fn hidden_commits_never_move_tied_rows_or_choose_which_fill_a_page() -> Test {
    let (server, client) = (Keys::new()?, Keys::new()?);
    let quiet = board(&server, &client, 0)?;
    for hidden in HIDDEN {
        assert_eq!(board(&server, &client, hidden)?, quiet, "{hidden} hidden");
    }
    Ok(())
}

/// The statements a new peer is shown of an unordered query that holds
/// two of the five.
fn statements(server: &Keys, client: &Keys, hidden: i64) -> Test<ProjectionValue> {
    let w = World::new()?;
    for detail in ["d", "b", "e", "a", "c"] {
        hide(&w, hidden)?;
        w.home
            .session(w.author)?
            .act::<Print, _>(Run::Fresh, w.author, None, |d| {
                d.in_scope(SCOPE);
                let detail = BoundedString::new(detail)?;
                d.insert(Statement { detail })
            })?
            .executed()?;
    }
    let mut s = w.server(server, client, b"reader")?;
    s.register::<Statements>(|params| params.is_empty().then_some(Statements))?;
    let mut c = Client::new(
        client.identity(server)?,
        "localhost".try_into()?,
        s.verifying_key(),
    )?;
    c.subscribe(ProjectionStream::<Statements>::new(Vec::new()), None)?;
    let (_, _, WorthFrame::Reset { page, .. }) = handshake(&mut s, c)? else {
        return Err("expected a page".into());
    };
    Ok(page)
}

#[test]
fn an_unordered_page_past_its_limit_shows_the_same_rows_whatever_is_hidden() -> Test {
    let (server, client) = (Keys::new()?, Keys::new()?);
    let quiet = statements(&server, &client, 0)?;
    assert!(matches!(&quiet, ProjectionValue::Page(rows) if rows.len() == 2));
    for hidden in HIDDEN {
        let shown = statements(&server, &client, hidden)?;
        assert_eq!(shown, quiet, "{hidden} hidden");
    }
    Ok(())
}

//! What a socket and an event stream hold after a row moves between two
//! scopes their reader sees: every frame applied in turn is the page a
//! fresh request answers, in order. Both transports accept either validator.

use std::sync::Arc;

use super::bank::{
    self, binary, payload, request, subscribe, upgrade, Auth, Test, HIDDEN, MAIN_SCOPE,
};
use serde_json::{json, Value};
use worth_http::{
    ConnectionId, Error, HttpLimits, QueryCodec, Reactor, WorthBin, WorthFrame, WorthHttpRouter,
    WorthHttpServer,
};
use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, EntityRef, RebacPolicy, Rights, Timestamp,
    WorthEntity, WorthProgram, WorthQuery,
};
use worth_query_host::{Draft, Grant, GrantTarget, HomeId, Pace, Run, Session, SnapshotRead, MAIN};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia};

#[derive(WorthEntity)]
#[worth(name = "shelf.book")]
pub struct Book {
    pub rank: i64,
    pub copies: i64,
}

#[worth_query_host::action(name = "shelf.seed_books", writes(Book))]
pub fn seed_books(
    d: &mut Draft<'_, Shelf, SeedBooks>,
    count: i64,
) -> Result<Vec<EntityRef<Book>>, worth_query_host::Error> {
    (0..count)
        .map(|copies| d.insert(Book { rank: 1, copies }))
        .collect()
}

#[worth_query_host::action(name = "shelf.move_book", writes(Book))]
pub fn move_book(
    d: &mut Draft<'_, Shelf, MoveBook>,
    book: EntityRef<Book>,
    hidden: bool,
) -> Result<(), worth_query_host::Error> {
    d.move_scope(book, if hidden { HIDDEN } else { MAIN_SCOPE })
}

#[worth_query_host::action(name = "shelf.set_copies", writes(Book::COPIES))]
pub fn set_copies(
    d: &mut Draft<'_, Shelf, SetCopies>,
    book: EntityRef<Book>,
    copies: i64,
) -> Result<(), worth_query_host::Error> {
    d.set(book, Book::COPIES, copies)
}

/// Four of the books; every one ties on its rank.
#[derive(Default, WorthQuery)]
#[worth(name = "shelf.top", from = Book, public, order_by(rank), select(rank, copies), limit = 4)]
pub struct Top;

// No right is inherited through a relation here, so a move between readable
// scopes leaves the reader's authority, and its open streams, as they were.
worth_program! {
    pub struct Shelf;
    name: "shelf",

    declare: [Book, SeedBooks, MoveBook, SetCopies, Top],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

impl QueryCodec<Top> for Auth {
    fn decode(_: &Value) -> Result<Top, Error> {
        Ok(Top)
    }
}

struct World {
    server: WorthHttpServer<Shelf>,
    editor: Session<Shelf>,
    /// The books, in entity order.
    books: Vec<EntityRef<Book>>,
}

fn shelf(count: i64) -> Test<World> {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(100)));
    let key = CursorKey::new([3; 32]);
    let config = HomeConfig::new(HomeId::from_bytes([9; 16]), clock, key);
    let home = worth_query_open::HomeBuilder::<Shelf>::new(RamMedia::new(&RamDisk::new()), config)
        .open()?
        .0;
    let clerk = home.govern(|tx| tx.set_principal(b"clerk", true))?.0;
    let teller = home.govern(|tx| tx.set_principal(b"teller", true))?.0;
    let branch = Rights::of(&[Ability::Enter, Ability::Commit]);
    let rows = Rights::of(&[Ability::Read, Ability::Write]);
    let grants = [
        (GrantTarget::Branch(MAIN), branch),
        (GrantTarget::Scope(MAIN_SCOPE), rows),
        (GrantTarget::Scope(HIDDEN), rows),
    ];
    for (at, (target, rights)) in grants.into_iter().enumerate() {
        for (name, who) in [("clerk", clerk), ("teller", teller)] {
            let id = worth_query_host::grant_named(format!("{name}{at}").as_bytes());
            home.govern(|tx| tx.grant(&Grant::allow(id, who, rights, target)))?;
        }
    }
    let editor = home.session(teller)?;
    let mut books = editor.act(Run::fresh(SeedBooks { count }))?.executed()?.0;
    books.sort_by_key(|book| book.id());
    let mut routes = WorthHttpRouter::<Shelf>::new();
    routes.paced_query::<Top, Auth>("/board", Pace::immediate())?;
    Ok(World {
        server: WorthHttpServer::new(home, routes, Auth, HttpLimits::default())?,
        editor,
        books,
    })
}

fn turn<P: WorthProgram>(r: &mut Reactor<'_, P>, id: ConnectionId, input: &[u8]) -> Test<Vec<u8>> {
    let mut out = Vec::new();
    assert!(
        !r.step(id, input, &mut out)?.closed,
        "the stream stays open"
    );
    Ok(out)
}

fn event(bytes: &[u8]) -> Test<WorthFrame> {
    let text = std::str::from_utf8(bytes)?;
    let (_, data) = text.split_once("data: ").ok_or("missing event data")?;
    Ok(serde_json::from_str(data.trim())?)
}

/// What a client builds from the frames it receives.
#[derive(Debug, Default, PartialEq)]
struct Mirror {
    rows: Vec<Value>,
    cursor: String,
}

impl Mirror {
    fn apply(&mut self, frame: WorthFrame) -> Test {
        if let WorthFrame::Reset { page, cursor } = frame {
            self.rows = page.as_array().ok_or("missing page")?.clone();
            self.cursor = cursor;
        } else if let WorthFrame::Delta { changes, cursor } = frame {
            for change in &changes {
                self.change(change)?;
            }
            self.cursor = cursor;
        } else {
            return Err(format!("no page in {frame:?}").into());
        }
        Ok(())
    }

    fn change(&mut self, change: &Value) -> Test {
        if let Some(update) = change.get("Update") {
            let held = (self.rows.iter_mut()).find(|row| row.get("id") == update.get("id"));
            let fields = held.and_then(|row| row.get_mut("fields"));
            let fields = (fields.and_then(Value::as_object_mut)).ok_or("an unknown row")?;
            for (field, now) in update["patch"].as_object().ok_or("missing patch")? {
                fields.insert(field.clone(), now.clone());
            }
        } else if let Some(enter) = change.get("Enter") {
            let at = usize::try_from(enter["at"].as_u64().ok_or("missing place")?)?;
            self.rows.insert(at, enter["row"].clone());
        } else {
            let left = change.get("Leave").ok_or("unknown change")?;
            self.rows.retain(|row| row["id"] != *left);
        }
        Ok(())
    }
}

/// The page and its tag as a fresh request answers them.
fn fresh<P: WorthProgram>(r: &mut Reactor<'_, P>) -> Test<(Mirror, Value)> {
    let id = r.connect(None)?;
    let answer = String::from_utf8(turn(r, id, &request("GET", "/board", "", ""))?)?;
    r.disconnect(id);
    let (head, body) = answer.split_once("\r\n\r\n").ok_or("missing body")?;
    let tag = (head.lines())
        .find_map(|line| line.strip_prefix("ETag: "))
        .ok_or("missing tag")?;
    let page: Value = serde_json::from_str(body)?;
    Ok((
        Mirror {
            rows: page
                .get("rows")
                .and_then(Value::as_array)
                .ok_or("missing rows")?
                .clone(),
            cursor: tag.trim_matches('"').to_owned(),
        },
        page.get("next_cursor")
            .ok_or("missing continuation")?
            .clone(),
    ))
}

/// One field of each row of a page, in the page's order.
fn column(rows: &[Value], field: &str) -> Test<Vec<Value>> {
    let values = (rows.iter()).map(|row| row.get("fields")?.get(field).cloned());
    Ok(values.collect::<Option<_>>().ok_or("missing field")?)
}

#[test]
fn a_visible_move_preserves_the_socket_order_through_the_next_patch() -> Test {
    let w = shelf(6)?;
    let mut r = w.server.reactor()?;
    let (socket, events) = (r.connect(None)?, r.connect(None)?);
    turn(&mut r, socket, &upgrade())?;
    let (mut binary_page, mut event_page) = (Mirror::default(), Mirror::default());
    let reset = turn(&mut r, socket, &binary(&subscribe())?)?;
    binary_page.apply(WorthBin::decode(payload(&reset)?)?)?;
    let accept = "Accept: text/event-stream\r\n";
    let reset = turn(&mut r, events, &request("GET", "/board", accept, ""))?;
    event_page.apply(event(&reset)?)?;
    let (opened, continuation) = fresh(&mut r)?;
    assert_eq!(binary_page, event_page);
    assert_eq!(binary_page.rows, opened.rows);
    assert!(continuation.is_string());
    assert_ne!(binary_page.cursor, opened.cursor);
    let last = *w.books.get(3).ok_or("missing book")?;
    for (at, &book) in w.books.iter().enumerate() {
        let before = fresh(&mut r)?;
        for scope in [HIDDEN, MAIN_SCOPE, HIDDEN] {
            w.editor
                .act(Run::fresh(MoveBook {
                    book,
                    hidden: scope == HIDDEN,
                }))?
                .executed()?;
            for stream in [socket, events] {
                assert!(
                    turn(&mut r, stream, &[])?.is_empty(),
                    "a move tells nothing"
                );
            }
            assert_eq!(fresh(&mut r)?, before, "nor changes the page or its tag");
        }
        // Patch the last book on the page.
        let count = 100 + i64::try_from(at)?;
        w.editor
            .act(Run::fresh(SetCopies {
                book: last,
                copies: count,
            }))?
            .executed()?;
        let update = turn(&mut r, socket, &[])?;
        let update = WorthBin::decode(payload(&update)?)?;
        let WorthFrame::Delta { changes, .. } = &update else {
            return Err(format!("expected one sparse patch, not {update:?}").into());
        };
        let patches: Vec<_> = (changes.iter())
            .map(|change| change.pointer("/Update/patch"))
            .collect();
        assert_eq!(patches, [Some(&json!({ "copies": count }))]);
        binary_page.apply(update)?;
        event_page.apply(event(&turn(&mut r, events, &[])?)?)?;
        let (now, _) = fresh(&mut r)?;
        assert_eq!(column(&now.rows, "copies")?.last(), Some(&json!(count)));
        assert_eq!(binary_page.rows, now.rows);
        assert_eq!(binary_page, event_page);
    }
    Ok(())
}

/// Where rights are inherited through a relation, a visible move may move
/// any of them, so the open stream is closed rather than trusted; the
/// client purges, and the page it subscribes to next is the fresh one.
#[test]
fn a_visible_move_under_inherited_rights_closes_the_socket_for_a_fresh_page() -> Test {
    use super::bank::{create, open, step, ws, Account, Board, MoveAccountScope};
    let w = open()?;
    let read = Rights::of(&[Ability::Read]);
    let at = GrantTarget::Scope(HIDDEN);
    w.home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"second"),
            w.clerk,
            read,
            at,
        ))
    })?;
    let editor = w.home.session(w.teller)?;
    let second = create(&editor, MAIN_SCOPE, 60)?;
    let first = std::cmp::min_by_key(second, w.account, |row| row.id());
    let mut r = w.server.reactor()?;
    let (socket, _) = ws(&mut r)?;
    editor
        .act(Run::fresh(MoveAccountScope {
            account: first,
            hidden: true,
        }))?
        .executed()?;
    let mut out = Vec::new();
    assert!(r.step(socket, &[], &mut out)?.closed);
    assert_eq!(out, [0x82, 2, 1, 9, 0x88, 2, 0x0f, 0xa3]);
    w.balance(77)?;
    let (again, reset) = ws(&mut r)?;
    let WorthFrame::Reset { page, .. } = WorthBin::decode(payload(&reset)?)? else {
        return Err("missing reset".into());
    };
    let fresh = w.home.session(w.clerk)?.pin()?.query(Board)?;
    let expected = (fresh.rows().iter())
        .map(|row| Ok(json!(row.value(Account::BALANCE)?.present())))
        .collect::<Test<Vec<Value>>>()?;
    let shown = column(page.as_array().ok_or("missing page")?, "balance")?;
    assert_eq!(shown, expected);
    let mut balances = [(second, json!(60)), (w.account, json!(77))];
    balances.sort_by_key(|(row, _)| row.id());
    assert_eq!(shown, balances.map(|(_, balance)| balance));
    assert!(step(&mut r, again, &[])?.is_empty());
    Ok(())
}

fn socket_credit(r: &mut Reactor<'_, bank::Bank>, token: String) -> Test<Value> {
    let id = r.connect(None)?;
    bank::step(r, id, &upgrade())?;
    let frame = WorthFrame::Action {
        path: "/deposit".into(),
        input: json!(4),
        key: "socket-credit".into(),
        expected: Some(worth_http::ExpectedHead::new(token)),
    };
    let reply = bank::step(r, id, &binary(&frame)?)?;
    let WorthFrame::Answer(answer) = WorthBin::decode(payload(&reply)?)? else {
        return Err("missing action answer".into());
    };
    Ok(answer)
}

fn http_credit(r: &mut Reactor<'_, bank::Bank>, token: &str) -> Test<String> {
    let id = r.connect(None)?;
    let headers = format!("If-Match: \"{token}\"\r\nIdempotency-Key: http-credit\r\n");
    Ok(String::from_utf8(bank::step(
        r,
        id,
        &request("POST", "/deposit", &headers, "4"),
    )?)?)
}

fn paged_board() -> Test<bank::World> {
    let w = bank::open()?;
    w.home
        .session(w.teller)?
        .act(Run::fresh(bank::BulkAccounts { start: 51, end: 71 }))?
        .executed()?;
    Ok(w)
}

#[test]
fn a_paged_http_etag_authorizes_the_same_socket_write() -> Test {
    let w = paged_board()?;
    let mut r = w.server.reactor()?;
    let (page, next) = fresh(&mut r)?;
    assert!(next.is_string());
    assert_eq!(
        socket_credit(&mut r, page.cursor)?,
        json!({"outcome":"Executed","result":54})
    );
    Ok(())
}

#[test]
fn a_paged_event_stream_cursor_authorizes_the_same_http_write() -> Test {
    let w = paged_board()?;
    let mut r = w.server.reactor()?;
    let (page, next) = fresh(&mut r)?;
    assert!(next.is_string());
    let (_, reset) = bank::sse(&mut r)?;
    let WorthFrame::Reset { cursor, page: rows } = event(&reset)? else {
        return Err("missing reset".into());
    };
    assert_eq!(rows, Value::Array(page.rows));
    let response = http_credit(&mut r, &cursor)?;
    assert!(response.starts_with("HTTP/1.1 200 "), "{response}");
    assert!(response.ends_with(r#"{"outcome":"Executed","result":54}"#));
    Ok(())
}

#[test]
fn a_new_continuation_invalidates_the_last_page_etag_on_both_transports() -> Test {
    let w = bank::open()?;
    let teller = w.home.session(w.teller)?;
    // Fill the declared page with region 4 so region 5 sorts strictly after it.
    for balance in 51..70 {
        bank::create(&teller, MAIN_SCOPE, balance)?;
    }
    let mut r = w.server.reactor()?;
    let (before, next) = fresh(&mut r)?;
    assert!(next.is_null());
    let (_, reset) = bank::sse(&mut r)?;
    let WorthFrame::Reset { cursor, .. } = event(&reset)? else {
        return Err("missing reset".into());
    };
    assert_ne!(before.cursor, cursor);
    teller
        .act(Run::fresh(bank::BulkAccounts { start: 70, end: 71 }))?
        .executed()?;
    let (after, next) = fresh(&mut r)?;
    assert!(next.is_string());
    assert_eq!(before.rows, after.rows);
    assert_ne!(before.cursor, after.cursor);
    let response = http_credit(&mut r, &before.cursor)?;
    assert!(response.starts_with("HTTP/1.1 412 "), "{response}");
    assert_eq!(
        socket_credit(&mut r, before.cursor)?.get("status"),
        Some(&json!(412))
    );
    // The same change preserves the stream's representation.
    let accepted = http_credit(&mut r, &cursor)?;
    assert!(accepted.starts_with("HTTP/1.1 200 "), "{accepted}");
    Ok(())
}

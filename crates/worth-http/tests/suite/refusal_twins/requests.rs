//! The requests the clerk sends, and the server that answers them.

use serde_json::json;
use worth_http::*;
use worth_query_decl::{BoundedString, EntityId, EntityRef, Timestamp};
use worth_query_host::{Draft, Error as Refused, Precondition, Run, RunKey, MAIN};
use worth_query_ops::OpsDraftAdvancedExt;

use super::super::bank::caller;

use super::program::{
    note, AboutOp, Edit, EditOp, Note, Rows, Test, Ties, Twin, World, CAP, CONTESTED, HIDDEN_CODE,
    HIDDEN_NAME, SEALED,
};

use Told::{Alike, Withheld};

/// How the server answers one request across the homes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Told {
    /// The same bytes whatever stands in the sealed partition.
    Alike(&'static str),
    /// Landed or refused by a rule the program declares over rows the
    /// clerk may not read. That one bit is the program's own disclosure;
    /// the refusal says no more than that something was not found.
    Withheld,
}

/// Not a refusal: the request is served.
pub const EXECUTED: &str = "executed";
const ABSENT: Told = Alike("HOST_NOT_FOUND");

/// Writes a clerk may ask for, each by its wire name.
pub const EDITS: &[(&str, Told)] = &[
    ("contest the table", Withheld),
    ("pass the public cap", Alike("REL_GATE_REFUSED")),
    ("expect a moved head", Alike("REL_HEAD_MOVED")),
    ("read the withheld field", Alike("HOST_WITHHELD")),
    ("expect the withheld field", Alike("HOST_WITHHELD")),
    ("take the hidden code", Withheld),
    ("insert the hidden code", Withheld),
    ("take the hidden name", Withheld),
    ("name the hidden row", ABSENT),
    ("read the hidden row", ABSENT),
    ("set the hidden row", ABSENT),
    ("add to the hidden row", ABSENT),
    ("clear the hidden row", ABSENT),
    ("expect the hidden stamp", ABSENT),
    ("delete the hidden row", ABSENT),
    ("move the hidden row", ABSENT),
    ("move into the hidden scope", Alike("NOT_FOUND")),
    ("point at the hidden row", Alike(EXECUTED)),
    ("tie to the hidden row", ABSENT),
    ("tie from the hidden row", ABSENT),
    ("tie to the row a hidden row may hold", Withheld),
    ("untie from the hidden row", ABSENT),
    ("untie to the hidden row", ABSENT),
    ("delete the row a hidden row may hold", Withheld),
];

/// The same reads and writes with the hidden row as the action's subject,
/// and the routes that reach it without an action.
pub const ROUTES: &[(&str, Told)] = &[
    ("act about the hidden row", Alike(EXECUTED)),
    ("download from the hidden row", Alike("NOT_FOUND")),
    ("upload to the hidden row", ABSENT),
    ("upload beside the hidden row", Alike(EXECUTED)),
    ("no such route", Alike("NOT_FOUND")),
    ("no such method", Alike("INVALID_REQUEST")),
    ("malformed input", Alike("INVALID_REQUEST")),
    ("no credentials", Alike("UNAUTHENTICATED")),
    ("unknown principal", Alike("UNAUTHENTICATED")),
];

struct Wire;

impl ActionCodec<EditOp> for Wire {
    type Output = ();
    fn decode_input(json: &serde_json::Value) -> Result<EditOp, Error> {
        let s = json.as_str().ok_or(Error::Invalid)?;
        Ok(EditOp {
            what: BoundedString::new(s).map_err(|_| Error::Invalid)?,
        })
    }
}

struct About;

impl ActionCodec<AboutOp> for About {
    type Output = ();
    fn decode_input(json: &serde_json::Value) -> Result<AboutOp, Error> {
        let bytes: [u8; 16] = serde_json::from_value(json.clone()).map_err(|_| Error::Invalid)?;
        let target = EntityRef::new(EntityId::from_le_bytes(bytes)).map_err(|_| Error::Invalid)?;
        Ok(AboutOp { target })
    }

    fn subject(input: &AboutOp, _: EntityId) -> EntityId {
        input.target.id()
    }
}

struct Auth;

impl HttpAuthenticator for Auth {
    fn authenticate(&self, headers: &http::HeaderMap, _: Timestamp) -> Option<AuthenticatedCaller> {
        headers
            .get("authorization")
            .map(|name| caller(name.as_bytes()))
    }
}

fn apply(d: &mut Draft<'_, Twin, EditOp>, what: &str, rows: Rows) -> Result<(), Refused> {
    let Rows {
        shown,
        other,
        hidden,
    } = rows;
    match what {
        "contest the table" => d.set(shown, Note::LABEL, CONTESTED)?,
        "pass the public cap" => d.set(shown, Note::LABEL, CAP + 1)?,
        "read the withheld field" => drop(d.read_field(shown, Note::SALARY)?),
        "expect the withheld field" => drop(d.expect_field(shown, Note::SALARY, Some(40))?),
        "take the hidden code" => d.set(shown, Note::CODE, HIDDEN_CODE)?,
        "insert the hidden code" => drop(d.insert(note(4, HIDDEN_CODE))?),
        "take the hidden name" => drop(d.name_entity(other, "twin.names", HIDDEN_NAME)?),
        "name the hidden row" => drop(d.name_entity(hidden, "twin.names", b"again")?),
        "read the hidden row" => {
            let _ = d
                .get_row(hidden)?
                .ok_or_else(|| Refused::not_found_entity(hidden.id()))?;
        }
        "set the hidden row" => d.set(hidden, Note::LABEL, 5)?,
        "add to the hidden row" => d.add(hidden, Note::COUNT, 1)?,
        "clear the hidden row" => {
            d.set(hidden, Note::POINTS_TO, None)?;
        }
        "expect the hidden stamp" => {
            d.require(Precondition::Stamp {
                entity: hidden.id(),
                stamp: None,
            })?;
        }
        "delete the hidden row" => d.delete(hidden)?,
        "move the hidden row" => d.move_scope(hidden, super::program::OPEN)?,
        "move into the hidden scope" => d.move_scope(shown, SEALED)?,
        "point at the hidden row" => d.set(shown, Note::POINTS_TO, Some(hidden))?,
        "tie to the hidden row" => d.relate::<Ties>(shown, hidden)?,
        "tie from the hidden row" => d.relate::<Ties>(hidden, shown)?,
        "tie to the row a hidden row may hold" => d.relate::<Ties>(other, shown)?,
        "untie from the hidden row" => d.unrelate::<Ties>(hidden, shown)?,
        "untie to the hidden row" => d.unrelate::<Ties>(shown, hidden)?,
        "delete the row a hidden row may hold" => d.delete(shown)?,
        _ => return Err(Refused::live_closed()),
    }
    Ok(())
}

pub fn server(world: &World) -> Test<WorthHttpServer<Twin>> {
    let (rows, stale) = (world.rows, world.stale);
    let clerk = world.home.session(world.clerk.principal())?;
    let mut routes = WorthHttpRouter::<Twin>::new();
    routes.action::<EditOp, Wire>("/edit", move |d, input| {
        if input.what.as_str() == "expect a moved head" {
            clerk
                .act(
                    Run::reviewed(
                        &stale,
                        RunKey::unbounded([8; 32]),
                        clerk.principal(),
                        super::program::Review {},
                    ),
                    |_, _| Err::<(), _>(Refused::live_closed()),
                )?
                .executed()?;
            return Ok(());
        }
        Ok(apply(d, input.what.as_str(), rows)?)
    })?;
    routes.action::<AboutOp, About>("/about", move |d, _| {
        Ok(d.set(rows.other, Note::LABEL, 6)?)
    })?;
    for (path, row) in [("/hidden-file", rows.hidden), ("/shown-file", rows.shown)] {
        let target = BlobTarget::Fixed(MAIN, row);
        routes.blob::<Edit, _, _, _>(path, target, Note::FILE, [6; 32])?;
    }
    let limits = HttpLimits::default();
    Ok(WorthHttpServer::new(
        world.home.clone(),
        routes,
        Auth,
        limits,
    )?)
}

const JSON: &str = "Content-Type: application/json\r\n";
const FORM: &str = "Content-Type: multipart/form-data; boundary=\"abc\"\r\n";
const PART: &str = "--abc\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a\"\r\nContent-Type: application/octet-stream\r\n\r\nbytes\r\n--abc--\r\n";

fn request(line: &str, who: Option<&str>, headers: &str, body: &str) -> Vec<u8> {
    let who = who.map_or(String::new(), |who| format!("Authorization: {who}\r\n"));
    let length = body.len();
    format!("{line} HTTP/1.1\r\nHost: twin\r\n{who}{headers}Content-Length: {length}\r\n\r\n{body}")
        .into_bytes()
}

/// The exact bytes the clerk sends for `what`: the same in every home.
pub fn bytes(what: &str, hidden: EntityRef<Note>) -> Vec<u8> {
    let clerk = Some("clerk");
    let edit = json!("set the hidden row").to_string();
    match what {
        "act about the hidden row" => {
            let id = json!(hidden.id().to_le_bytes()).to_string();
            request("POST /about", clerk, JSON, &id)
        }
        "download from the hidden row" => request("GET /hidden-file", clerk, "", ""),
        "upload to the hidden row" => request("POST /hidden-file", clerk, FORM, PART),
        "upload beside the hidden row" => request("POST /shown-file", clerk, FORM, PART),
        "no such route" => request("POST /nowhere", clerk, JSON, &edit),
        "no such method" => request("PATCH /edit", clerk, JSON, &edit),
        "malformed input" => request("POST /edit", clerk, JSON, "{"),
        "no credentials" => request("POST /edit", None, JSON, &edit),
        "unknown principal" => request("POST /edit", Some("ghost"), JSON, &edit),
        edit => request("POST /edit", clerk, JSON, &json!(edit).to_string()),
    }
}

/// Everything the server writes back: status line, headers and body.
pub fn answer(server: &WorthHttpServer<Twin>, input: &[u8]) -> Test<Vec<u8>> {
    let mut reactor = server.reactor()?;
    let id = reactor.connect(None)?;
    let (mut out, mut rest) = (Vec::new(), input);
    for _ in 0..256 {
        let step = reactor.step(id, rest, &mut out)?;
        rest = rest.split_at(step.consumed).1;
        if step.closed || (rest.is_empty() && !step.wants_write && !step.needs_step) {
            return Ok(out);
        }
    }
    Err("the exchange did not finish".into())
}

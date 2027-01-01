use std::sync::Arc;
use worth::http::{
    AuthenticatedCaller, HeaderMap, HttpAuthenticator, HttpLimits, WireOutput, WorthHttpServer,
};
use worth::open::*;
use worth::prelude::*;

#[entity(name = "fund.period", edits(insert))]
pub struct Period {
    pub revision: u32,
    pub closed: bool,
}

#[derive(Clone, Eq, PartialEq, WorthEntity)]
#[worth(name = "fund.case", binary)]
pub struct CloseCase {
    pub revision: u32,
}

#[read(program = Fund, name = "fund.review")]
pub fn close_case_of(r: &Reads, period: EntityRef<Period>) -> Answer<CloseCase> {
    Ok(CloseCase {
        revision: r.at(period).revision()?,
    })
}

const TWO: QuorumExpr = QuorumExpr::AtLeast {
    count: std::num::NonZeroU8::MIN.saturating_add(1),
    ability: Ability::Approve,
    distinct_from_authors: true,
};

#[action(name = "fund.close", subject = period, writes(Period::CLOSED),
    fresh_auth(max_age_secs = 300, single_use), quorum(TWO, reviewing = close_case_of))]
pub fn close(d: &mut Draft<'_, Fund, Close>, period: EntityRef<Period>) -> Result<(), Error> {
    d.set(period, Period::CLOSED, true)
}

program! {
    pub struct Fund;
    name: "fund",
    declare: [Period, CloseCaseOf, Close],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    expose Api at "/v1" { act Close => "periods/{period}/close", }
}

#[role(
    name = "fund.desk",
    main(Enter, Commit, Read, Write),
    Period(Read, Write)
)]
pub struct Desk;
#[role(name = "fund.officer", main(Enter, Read, Approve), Period(Read))]
pub struct Officer;

struct Tokens;
impl HttpAuthenticator for Tokens {
    fn authenticate(&self, headers: &HeaderMap, _: Timestamp) -> Option<AuthenticatedCaller> {
        let key = match headers.get("authorization")?.to_str().ok()? {
            "Bearer desk-token" => "desk",
            "Bearer first-token" => "first",
            "Bearer second-token" => "second",
            _ => return None,
        };
        Some(AuthenticatedCaller {
            principal_key: key.as_bytes().into(),
            purpose: None,
            session_id: None,
            expires_at: None,
            standing: None,
        })
    }
}

struct Confirmation;
impl FreshAuthenticator for Confirmation {
    type Credential = (EntityId, IntentDigest, GrantTarget);
    fn authenticate(
        &self,
        r: FreshAuthRequest<'_>,
        c: &Self::Credential,
    ) -> Option<AuthenticatedEvent> {
        (r.principal == c.0 && r.intent == c.1 && r.coverage == [c.2])
            .then(|| AuthenticatedEvent::new(42, Timestamp::from_unix_micros(1)))
    }
}

#[test]
fn closing_requires_two_votes_and_a_fresh_confirmation() -> Result<(), Box<dyn std::error::Error>> {
    let issuer = FreshAuthIssuer::new(Confirmation);
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1)));
    let config = HomeConfig::new(HomeId::from_bytes([1; 16]), clock, CursorKey::new([7; 32]))
        .action_issuer::<Close, _>(&issuer);
    let (home, _) = HomeBuilder::<Fund>::new(RamMedia::new(&RamDisk::new()), config).open()?;
    let desk = home.enroll("desk", Desk)?;
    home.enroll("first", Officer)?;
    home.enroll("second", Officer)?;
    let s = home.session(desk)?;
    let period = s.act(Period::insert(NewPeriod {
        revision: 3,
        closed: false,
    }))?;
    let plan = s.plan(Close { period })?;
    let event = (desk, plan.intent(), GrantTarget::Entity(period.id()));
    let mut routes = Api::router()?;
    routes.step_up(move |who, challenge, credential| {
        if credential != "confirmed" {
            return None;
        }
        issuer
            .issue(
                &event,
                who,
                challenge.intent(),
                challenge.coverage().iter().copied(),
            )
            .ok()
    });
    let server = WorthHttpServer::new(home, routes, Tokens, HttpLimits::default())?;
    let id = EntityRef::<Period>::ENCODE(&period)?;
    let path = format!("/v1/periods/{}/close", id.as_str().ok_or("id")?);
    let post = |who: &str,
                verb: &str,
                body: &str,
                proof: &str,
                status: u16|
     -> Result<String, Box<dyn std::error::Error>> {
        let request = format!(
            "POST {path}/{verb} HTTP/1.1\r\nHost: fund\r\n\
            Authorization: Bearer {who}-token\r\n{proof}Content-Type: application/json\r\n\
            Content-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let mut reactor = server.reactor()?;
        let connection = reactor.connect(None)?;
        let mut bytes = Vec::new();
        reactor.step(connection, request.as_bytes(), &mut bytes)?;
        let response = String::from_utf8(bytes)?;
        assert!(
            response.starts_with(&format!("HTTP/1.1 {status} ")),
            "{response}"
        );
        Ok(response)
    };
    let review = post("desk", "plan", "{}", "", 200)?;
    assert!(review.contains(r#""review":{"revision":3}"#));
    let digest = plan.digest();
    assert!(review.contains(&format!(r#""digest":"{digest}""#)));
    let body = format!(r#"{{"digest":"{digest}","payload":{{}}}}"#);
    let proof = "Worth-Proof: confirmed\r\n";
    post("first", "approve", &body, "", 200)?;
    post("desk", "execute", &body, proof, 404)?;
    post("second", "approve", &body, "", 200)?;
    assert!(post("desk", "execute", &body, "", 401)?.contains("WorthStepUp"));
    assert!(!s.pin()?.view(period)?.closed);
    post("desk", "execute", &body, proof, 200)?;
    assert!(s.pin()?.view(period)?.closed);
    assert!(post("desk", "execute", &body, proof, 401)?.contains("WorthStepUp"));
    Ok(())
}

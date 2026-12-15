//! Conformance with `proofs/quint/sso/token_lifecycle.qnt`. One script
//! drives a real identity home through sign-ins, rotations, a reused
//! token, a replayed code, sign-outs, a deactivation and expiries, archives it from a
//! point partway through and restores that point applying every later
//! revocation. Its ITF trace must equal the committed file, which
//! `run_quint.py trace` replays through `TokenLifecycleTrace`. Set
//! `WORTH_BLESS_TRACES=1` to rewrite it after an intended change.
use super::{fixture::*, restore::*};
use std::{sync::Arc, time::Duration};
use worth_query_host::{LaterAuthority, ManualClock};
use worth_sso::*;

const TRACE: &str = include_str!("../../../../proofs/quint/sso/token_lifecycle.itf.json");
const CLERK: u8 = 1;
const TELLER: u8 = 2;
/// The model's tick: a family's refresh lifetime and a code's are two.
const TICK: Duration = Duration::from_secs(30);

/// One call of the script. Families and codes are numbered from 1 in the
/// order the home began or issued them.
#[derive(Clone, Copy)]
enum Call {
    SignIn(u8),
    /// The refresh token family `.0` was given at generation `.1`.
    Rotate(usize, usize),
    Logout(usize),
    Everywhere(u8),
    Deactivate(u8),
    Issue(u8),
    Exchange(usize),
    Advance,
    Cut,
}

const SCRIPT: [Call; 27] = [
    Call::SignIn(CLERK),
    Call::SignIn(CLERK),
    Call::SignIn(TELLER),
    Call::Rotate(1, 0),
    Call::Cut,
    Call::Logout(2),
    Call::Logout(2),
    Call::Rotate(1, 1),
    Call::Rotate(1, 0),
    Call::Rotate(1, 2),
    Call::Issue(CLERK),
    Call::Exchange(1),
    Call::Exchange(1),
    Call::Issue(CLERK),
    Call::SignIn(CLERK),
    Call::Everywhere(CLERK),
    Call::SignIn(CLERK),
    Call::Deactivate(CLERK),
    Call::SignIn(CLERK),
    Call::Exchange(2),
    Call::Rotate(6, 0),
    Call::Issue(TELLER),
    Call::Advance,
    Call::Rotate(3, 0),
    Call::Advance,
    Call::Rotate(3, 1),
    Call::Exchange(3),
];

pub fn int(value: usize) -> String {
    format!("{{ \"#bigint\": \"{value}\" }}")
}

pub fn string(value: &str) -> String {
    format!("\"{value}\"")
}

pub fn set(members: &[usize]) -> String {
    let members: Vec<String> = members.iter().map(|&m| int(m)).collect();
    format!("{{ \"#set\": [{}] }}", members.join(", "))
}

/// An ITF trace of flat record states, one line per state.
pub fn itf(states: &[Vec<(&str, String)>]) -> String {
    let lines: Vec<String> = states
        .iter()
        .enumerate()
        .map(|(index, fields)| {
            let fields: Vec<String> = fields
                .iter()
                .map(|(name, value)| format!("\"{name}\": {value}"))
                .collect();
            format!(
                "    {{ \"#meta\": {{ \"index\": {index} }}, {} }}",
                fields.join(", ")
            )
        })
        .collect();
    format!(
        "{{\n  \"#meta\": {{ \"format\": \"ITF\" }},\n  \"vars\": [\"trace\"],\n  \"states\": [\n{}\n  ]\n}}\n",
        lines.join(",\n")
    )
}

/// What a call answered, as the model names it.
fn outcome<T>(answer: Result<T, Error>) -> Test<(Option<T>, &'static str)> {
    Ok(match answer {
        Ok(value) => (Some(value), "ok"),
        Err(Error::TokenReuseDetected) => (None, "reuse"),
        Err(Error::FamilyRevoked) => (None, "revoked"),
        Err(Error::PrincipalSuspended) => (None, "suspended"),
        Err(Error::Expired) => (None, "expired"),
        Err(other) => return Err(format!("the script expects no other answer: {other}").into()),
    })
}

/// The call's arguments as the model reads them: op, family, code,
/// subject and generation.
type Args = (&'static str, usize, usize, u8, usize);

/// The restored child, once there is one: the families standing in it
/// and its revocation epoch.
type Child = Option<(Vec<usize>, u64)>;

struct Bench {
    idp: IdentityHome,
    clock: Arc<ManualClock>,
    families: Vec<[u8; 16]>,
    /// Each family's refresh tokens, by generation.
    tokens: Vec<Vec<RefreshTokenSecret>>,
    codes: Vec<AuthCode>,
    states: Vec<Vec<(&'static str, String)>>,
}

impl Bench {
    fn family(&self, n: usize) -> Test<[u8; 16]> {
        Ok(*self.families.get(n - 1).ok_or("no such family")?)
    }

    fn began(&mut self, session: Option<IssuedSession>) -> usize {
        let Some(session) = session else { return 0 };
        self.families.push(session.family_id);
        self.tokens.push(vec![session.refresh]);
        self.families.len()
    }

    fn call(&mut self, call: Call) -> Test<(Args, &'static str)> {
        Ok(match call {
            Call::SignIn(n) => {
                let (session, done) = outcome(self.idp.issue_session(auth(subject(n))))?;
                (("signIn", self.began(session), 0, n, 0), done)
            }
            Call::Rotate(family, generation) => {
                let chain = self.tokens.get(family - 1).ok_or("no such family")?;
                let token = chain.get(generation).ok_or("no such token")?;
                let (session, done) = outcome(self.idp.rotate_refresh(token, AUDIENCE))?;
                if let Some(session) = session {
                    self.tokens
                        .get_mut(family - 1)
                        .ok_or("no such family")?
                        .push(session.refresh);
                }
                (("rotate", family, 0, 0, generation), done)
            }
            Call::Logout(family) => {
                let (_, done) = outcome(self.idp.logout(self.family(family)?))?;
                (("logout", family, 0, 0, 0), done)
            }
            Call::Everywhere(n) => {
                let (_, done) = outcome(self.idp.logout_everywhere(subject(n)))?;
                (("everywhere", 0, 0, n, 0), done)
            }
            Call::Deactivate(n) => {
                let (_, done) = outcome(self.idp.deactivate_subject(subject(n)))?;
                (("deactivate", 0, 0, n, 0), done)
            }
            Call::Issue(n) => {
                let (code, done) = outcome(self.idp.issue_code(auth(subject(n))))?;
                let slot = self.codes.len() + 1;
                self.codes.extend(code);
                (("issue", 0, slot, n, 0), done)
            }
            Call::Exchange(code) => {
                let presented = self.codes.get(code - 1).ok_or("no such code")?;
                let (session, done) = outcome(self.idp.exchange_code(presented, AUDIENCE))?;
                (("exchange", self.began(session), code, 0, 0), done)
            }
            Call::Advance => {
                self.clock.advance(TICK)?;
                (("advance", 0, 0, 0, 0), "ok")
            }
            Call::Cut => (("cut", 0, 0, 0, 0), "ok"),
        })
    }

    fn observe(&mut self, args: Args, done: &str, child: &Child) -> Test {
        let (op, family, code, n, generation) = args;
        let mut active = Vec::new();
        for (index, id) in self.families.iter().enumerate() {
            if self.idp.is_family_active(*id)? {
                active.push(index + 1);
            }
        }
        let epoch = usize::try_from(self.idp.revocation_epoch()?)?;
        let (standing, child_epoch) = child.clone().unwrap_or_default();
        self.states.push(vec![
            ("op", string(op)),
            ("family", int(family)),
            ("code", int(code)),
            ("subject", int(n.into())),
            ("gen", int(generation)),
            ("outcome", string(done)),
            ("active", set(&active)),
            ("epoch", int(epoch)),
            ("born", child.is_some().to_string()),
            ("standing", set(&standing)),
            ("childEpoch", int(usize::try_from(child_epoch)?)),
        ]);
        Ok(())
    }
}

#[test]
fn a_real_identity_home_follows_the_token_lifecycle_model() -> Test {
    in_directory("lifecycle-trace", |path| {
        let clock = Arc::new(ManualClock::new(NOW));
        let home = directory_home(path, &clock)?;
        let custody = Arc::new(Custody::new()?);
        let idp = IdentityHome::open(home.clone(), custody.key_custody())?;
        for n in [CLERK, TELLER] {
            idp.register_subject(subject(n))?;
        }
        let mut bench = Bench {
            idp,
            clock: clock.clone(),
            families: Vec::new(),
            tokens: Vec::new(),
            codes: Vec::new(),
            states: Vec::new(),
        };
        bench.observe(("open", 0, 0, 0, 0), "ok", &None)?;
        let mut archiving = None;
        for call in SCRIPT {
            let (args, done) = bench.call(call)?;
            if let Call::Cut = call {
                archiving = Some(Archiving::begin(&home, path)?);
            }
            bench.observe(args, done, &None)?;
        }

        let archived = archiving.ok_or("the script cuts")?.end(&home)?;
        let restored = archived.restore("applied", &clock, LaterAuthority::Apply)?;
        let mut identity = RestoredIdentity::new(&restored, bench.idp.service_principal());
        let mut standing = Vec::new();
        for (index, id) in bench.families.iter().enumerate() {
            if identity.is_family_standing(*id)? {
                standing.push(index + 1);
            }
        }
        let child = Some((standing, identity.revocation_epoch()?));
        bench.observe(("restore", 0, 0, 0, 0), "ok", &child)?;
        restored.close()?;

        let produced = itf(&bench.states);
        if std::env::var_os("WORTH_BLESS_TRACES").is_some() {
            let committed = "../../proofs/quint/sso/token_lifecycle.itf.json";
            std::fs::write(
                format!("{}/{committed}", env!("CARGO_MANIFEST_DIR")),
                &produced,
            )?;
            return Ok(());
        }
        assert_eq!(
            produced, TRACE,
            "token_lifecycle.itf.json no longer matches production; replay it through the model and bless"
        );
        Ok(())
    })
}

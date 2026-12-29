/-
Why a caller refused by a sign-in or OAuth route learns nothing about the
subject it named: whether it exists, is suspended or holds other passkeys.

Conformance: `authRefusalVector`, `tokenRefusalVector` and
`requestRefusalVector` are the exact status and body of each route class's
refusal. The worth-sso suite
(`crates/worth-sso/tests/suite/formal_vectors.rs`) parses the lists from
this file and compares them with live refusals, and `refusal_vectors`
proves the model produces the same lists.
-/

/- Assumptions & Code-Path Map
System guarantee: twin identity homes differing only in whether the subject
a request names exists, is suspended or holds other passkeys answer every
refused request with the same response (`auth_refusal_indistinguishable`),
because every route's refusal is one fixed response that does not read the
reason (`refusal_ignores_its_reason`).

Assumptions:
  A1 Every route's handler maps any error to the route's one refusal and
     never reads the error: `WorthSso::mount` over `ROUTES`
     (crates/worth-sso/src/http/mod.rs). Mutant: a suspended subject's
     refusal told apart from an unknown one's.
  A2 An `/auth` route refuses with an empty `401`, `/oauth/token` with
     `invalid_grant` and every other OAuth route with `invalid_request`:
     `auth_refused` and `oauth_refused` (crates/worth-sso/src/http/reply.rs).
  A3 A sign-in answers its ceremony, then checks the passkey, then the
     subject's standing, and a refusal lands nothing:
     `IdentityHome::sign_in_with_passkey`
     (crates/worth-sso/src/identity/passkeys.rs). The reasons differ inside
     the home (`reasons_differ_inside`); only the response is external.
  A4 Response timing and logs are not part of the transcript (environment).
  Reachability: `reasons_differ_inside` refuses the twin worlds for three
  different reasons, and the vectors are the production responses.

Modeled Rust paths: crates/worth-sso/src/http/mod.rs,
  crates/worth-sso/src/http/reply.rs, crates/worth-sso/src/identity/passkeys.rs.

Unmodeled Rust paths: the responses of accepted requests, the cookie a
  sign-in sets, the redirects of `/oauth/authorize`
  (crates/worth-sso/src/http/oauth_routes.rs), and how long a refusal takes.

Rust witnesses:
  crates/worth-sso/tests/suite/formal_vectors.rs::each_route_class_refuses_with_the_lean_models_response
-/

namespace AuthNonInterference

/-- What a caller observes: status, content type, body and cookie. -/
structure Response where
  status : Nat
  media : List UInt8
  body : List UInt8
  cookie : List UInt8
  deriving DecidableEq, Repr

def bytes (text : String) : List UInt8 := text.toUTF8.data.toList

def authRefused : Response := ⟨401, [], [], []⟩

def oauthRefused (error : String) : Response :=
  ⟨400, bytes "application/json", bytes ("{\"error\":\"" ++ error ++ "\"}"), []⟩

inductive Route where
  | auth
  | token
  | otherOauth
  deriving DecidableEq, Repr

def refused : Route → Response
  | .auth => authRefused
  | .token => oauthRefused "invalid_grant"
  | .otherOauth => oauthRefused "invalid_request"

/-- Why the home refused, known only inside it. -/
inductive Reason where
  | lapsed
  | unknownCredential
  | suspended
  | unregisteredClient
  | replayed
  deriving DecidableEq, Repr

/-- What a route's handler answers for its outcome. -/
def respond (route : Route) : Except Reason Response → Response
  | .ok reply => reply
  | .error _ => refused route

theorem refusal_ignores_its_reason (route : Route) (first second : Reason) :
    respond route (.error first) = respond route (.error second) := by
  rfl

inductive Standing where
  | active
  | suspended
  deriving DecidableEq, Repr

/-- One identity home as a sign-in sees it: whether the ceremony is
unanswered and unexpired, and each passkey with its subject's standing. -/
structure World where
  challengeLive : Bool
  passkeys : List (Nat × Standing)

def signedIn : Response := ⟨200, bytes "application/octet-stream", [1], bytes "worth_sso"⟩

def signIn (world : World) (credential : Nat) : Except Reason Response :=
  if world.challengeLive = false then .error .lapsed
  else
    match world.passkeys.lookup credential with
    | none => .error .unknownCredential
    | some .suspended => .error .suspended
    | some .active => .ok signedIn

theorem auth_refusal_indistinguishable (route : Route) (first second : World)
    (credential : Nat) {reasonFirst reasonSecond : Reason}
    (firstRefused : signIn first credential = .error reasonFirst)
    (secondRefused : signIn second credential = .error reasonSecond) :
    respond route (signIn first credential) = respond route (signIn second credential) := by
  rw [firstRefused, secondRefused]
  exact refusal_ignores_its_reason route reasonFirst reasonSecond

/-- Twins: the subject unknown, suspended, holding another passkey, and a
lapsed challenge, each refused for its own reason. -/
theorem reasons_differ_inside :
    signIn ⟨true, []⟩ 5 = .error .unknownCredential ∧
    signIn ⟨true, [(5, .suspended)]⟩ 5 = .error .suspended ∧
    signIn ⟨true, [(6, .active)]⟩ 5 = .error .unknownCredential ∧
    signIn ⟨false, [(5, .active)]⟩ 5 = .error .lapsed ∧
    signIn ⟨true, [(5, .active)]⟩ 5 = .ok signedIn :=
  ⟨rfl, rfl, rfl, rfl, rfl⟩

/-- A response's status as two big-endian bytes, then its body. -/
def wire (response : Response) : List UInt8 :=
  [UInt8.ofNat (response.status / 256), UInt8.ofNat (response.status % 256)] ++ response.body

def authRefusalVector : Array UInt8 := #[1,145]

def tokenRefusalVector : Array UInt8 :=
  #[1,144,123,34,101,114,114,111,114,34,58,34,105,110,118,97,108,105,100,95,103,114,97,110,
    116,34,125]

def requestRefusalVector : Array UInt8 :=
  #[1,144,123,34,101,114,114,111,114,34,58,34,105,110,118,97,108,105,100,95,114,101,113,117,
    101,115,116,34,125]

theorem refusal_vectors :
    wire (refused .auth) = authRefusalVector.toList ∧
    wire (refused .token) = tokenRefusalVector.toList ∧
    wire (refused .otherOauth) = requestRefusalVector.toList := by
  decide

end AuthNonInterference

-- proof-mirror: crates/worth-relational-durability/src/durability/canonical_commit_artifact/value_table.rs:49-86 sha256:2f16c15e5e89c76bb907bd17d26dcb049c03fb4978c8da8093fcb2eefd5816d2
-- proof-mirror: crates/worth-relational-durability/src/durability/canonical_commit_artifact/value_table/encode.rs:19-45 sha256:64055079b8731cd51a6afd8c7ce4be969560012e11d3ae3fcdaf654c51b82652
-- proof-mirror: crates/worth-relational-durability/src/durability/canonical_commit_artifact/value_table/decode.rs:6-39 sha256:1a66e3428fb54d057168759cc08ad9c7df103e3a05095ea3d35f24d488e8e708
-- proof-mirror: crates/worth-relational-contracts/src/durability/canonical_commit_artifact/borrowed_payload/cursor.rs:198-214 sha256:c46760771534510b253627b2f6b736326f6549aed5df242a69120507a0220c7d
import Lean

namespace CommitValueTable

abbrev Token := List UInt8
abbrev Table := List Token

inductive Wire where
  | literal (bytes : Token)
  | reference (index : Nat)
  deriving DecidableEq, Repr

/-- MessagePack token boundaries are inputs to the table. Its indexes depend
only on byte equality and the order in which eligible tokens were declared. -/
def lookup (token : Token) : Table → Option Nat
  | [] => none
  | first :: rest =>
    if first == token then some 0 else (lookup token rest).map Nat.succ

theorem lookup_sound {token : Token} {table : Table} {index : Nat}
    (found : lookup token table = some index) : table[index]? = some token := by
  induction table generalizing index with
  | nil => simp [lookup] at found
  | cons first rest ih =>
    simp only [lookup] at found
    split at found
    · rename_i eq
      simp at found
      subst index
      simpa using eq
    · cases h : lookup token rest with
      | none => simp [h] at found
      | some previous =>
        simp [h] at found
        subst index
        exact ih h

def eligible (token : Token) : Bool := 6 < token.length

def encodeFrom (table : Table) : List Token → List Wire
  | [] => []
  | token :: rest =>
    if eligible token then
      match lookup token table with
      | some index => .reference index :: encodeFrom table rest
      | none => .literal token :: encodeFrom (table ++ [token]) rest
    else .literal token :: encodeFrom table rest

def decodeFrom (table : Table) : List Wire → Option (List Token)
  | [] => some []
  | .reference index :: rest => do
    let token ← table[index]?
    let remaining ← decodeFrom table rest
    pure (token :: remaining)
  | .literal token :: rest => do
    let next ← if eligible token then
      match lookup token table with
      | some _ => none
      | none => some (table ++ [token])
    else some table
    let remaining ← decodeFrom next rest
    pure (token :: remaining)

theorem roundTripFrom (table : Table) (tokens : List Token) :
    decodeFrom table (encodeFrom table tokens) = some tokens := by
  induction tokens generalizing table with
  | nil => rfl
  | cons token rest ih =>
    by_cases canIntern : eligible token = true
    · cases found : lookup token table with
      | none => simp [encodeFrom, decodeFrom, canIntern, found, ih]
      | some index =>
        simp [encodeFrom, decodeFrom, canIntern, found, lookup_sound found, ih]
    · simp [encodeFrom, decodeFrom, canIntern, ih]

def encode := encodeFrom []
def decode := decodeFrom []

theorem roundTrip (commit : List Token) : decode (encode commit) = some commit :=
  roundTripFrom [] commit

theorem canonicalInjective (first second : List Token) (equal : encode first = encode second) :
    first = second := by
  have decoded := congrArg decode equal
  simpa only [roundTrip, Option.some.injEq] using decoded

private def name : Token := [167, 101, 120, 97, 109, 112, 108, 101]

theorem declarationVector :
    encode [[146], name, name] = [.literal [146], .literal name, .reference 0] :=
  by decide

theorem pastEndVector :
    decode [.literal [146], .literal name, .reference 1] = none :=
  by decide

end CommitValueTable

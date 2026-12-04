-- proof-mirror: crates/worth-relational-durability/src/durability/canonical_commit_artifact/value_table.rs:54-91 sha256:5e78fd3c4f81e9541b0ca9461f8476e8dcce987cdfb29097e164ce4201fb294e
-- proof-mirror: crates/worth-relational-durability/src/durability/canonical_commit_artifact/value_table.rs:113-215 sha256:46d8163b4c6f9fc6af890dbac7cc4e4a8f4e5fcc1ae11ac4d983d5b869d4e987
-- proof-mirror: crates/worth-relational-durability/src/durability/canonical_commit_artifact/value_table/bulk.rs:17-37 sha256:75b13098970560578b019bcbd9855bdccd21fdf9b453879f23213ab3b67e7fed
-- proof-mirror: crates/worth-relational-durability/src/durability/canonical_commit_artifact/value_table/encode.rs:20-59 sha256:30cd0d6a45f2715bedcae59ea3c8cdced9d10b7c3d7a4f91b5b680240d504c95
-- proof-mirror: crates/worth-relational-durability/src/durability/canonical_commit_artifact/value_table/decode.rs:6-59 sha256:7c5a43964e52db2e2fc51ad634c1300f776c5aa3eb7b5f0277f5774e6d4111bb
-- proof-mirror: crates/worth-relational-contracts/src/durability/canonical_commit_artifact/borrowed_payload/cursor.rs:198-235 sha256:13f0c3e7e0ffba29707ca0b0b0135862fb4017fe4988a3c6809b778c96ed64b8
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

/-- A field boundary preserves the table left by the preceding tokens. -/
def declarationsAfter (table : Table) : List Token → Table
  | [] => table
  | token :: rest =>
    if eligible token then
      match lookup token table with
      | some _ => declarationsAfter table rest
      | none => declarationsAfter (table ++ [token]) rest
    else declarationsAfter table rest

theorem encodeAcrossBoundary (table : Table) (before after : List Token) :
    encodeFrom table (before ++ after) =
      encodeFrom table before ++ encodeFrom (declarationsAfter table before) after := by
  induction before generalizing table with
  | nil => rfl
  | cons token rest ih =>
    by_cases canIntern : eligible token = true
    · cases found : lookup token table <;>
        simp [encodeFrom, declarationsAfter, canIntern, found, ih]
    · simp [encodeFrom, declarationsAfter, canIntern, ih]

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

/-- A long value occurrence retains its own structural prefix even when
the table supplies its aligned byte suffix from a different occurrence. -/
structure Slice where
  headBytes : Token
  suffix : Token
  deriving DecidableEq, Repr

private def joinSlices : List Token → List Token → Option (List Slice)
  | [], [] => some []
  | headBytes :: prefixes, suffix :: suffixes =>
    (joinSlices prefixes suffixes).map (fun rest => ⟨headBytes, suffix⟩ :: rest)
  | _, _ => none

theorem joinExact (slices : List Slice) :
    joinSlices (slices.map Slice.headBytes) (slices.map Slice.suffix) = some slices := by
  induction slices with
  | nil => rfl
  | cons slice rest ih =>
    cases slice
    simp [joinSlices, ih]

def encodeSlices (slices : List Slice) : List Token × List Wire :=
  (slices.map Slice.headBytes, encode (slices.map Slice.suffix))

def decodeSlices (stored : List Token × List Wire) : Option (List Slice) :=
  (decode stored.2).bind (joinSlices stored.1)

theorem roundTripSlices (slices : List Slice) :
    decodeSlices (encodeSlices slices) = some slices := by
  simp [decodeSlices, encodeSlices, roundTrip, joinExact]

theorem canonicalSlicesInjective
    (first second : List Slice) (equal : encodeSlices first = encodeSlices second) :
    first = second := by
  have decoded := congrArg decodeSlices equal
  simpa only [roundTripSlices, Option.some.injEq] using decoded

end CommitValueTable

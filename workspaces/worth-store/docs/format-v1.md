# Store Format v1

This document describes the one on-disk format the Store reads and writes.
It is a pre-release format (Law 21): bytes in any other envelope are refused,
never upgraded in place.

All integers are little-endian. CRC32C is the Castagnoli polynomial
(reflected `0x82F63B78`), initial value `0xFFFFFFFF`, final XOR `0xFFFFFFFF`.

## Durable frame envelope

Every durable artifact except the WAL is one or more durable frames: a
48-byte header followed by the payload.

| Offset | Bytes | Field |
| ---: | ---: | --- |
| 0 | 8 | magic `WRST0001` |
| 8 | 1 | frame kind |
| 9 | 1 | envelope schema |
| 10 | 10 | record format declaration |
| 20 | 2 | header length, always 48 |
| 22 | 2 | reserved, zero |
| 24 | 4 | payload length |
| 28 | 8 | frame identity (generation, block or page generation) |
| 36 | 8 | page LSN (data frames only; zero otherwise) |
| 44 | 4 | seal: CRC32C of `header[0..44] ‖ payload` |

Frame kinds: bootstrap catalog `1`, root manifest `2`, inline page `3`,
extent chunk `4`, extent manifest `6`, free-space manifest header `7`, root
routing block `8`, segment membership block `9`, free-space membership block
`10`, root selector `11`, release custody head block `12`.

Envelope schemas: `2` for every kind, and `3` for a root routing block that
carries selected-route metadata. The Store format version is `1`.

The seal is written once, after every other header field is final, in one
CRC32C pass. A decoder checks the magic, kind, schema, format, length, reserved
bytes, the seal, and then the page-LSN rule; any covered bit flip or truncation
is refused.

## Data frames

Inline pages and extent chunks are data frames. Their page LSN is the LSN of
the last WAL record that changed them. A data frame is built unsealed by its
encoder, which records the subject (page generation cell or chunk
coordinate), format and page LSN it wrote. A commit admits the unsealed frame
by those recorded facts, binds it to its WAL range, and seals it once at the
page LSN the range reaches. Abandoning the binding restores the unsealed
frame at its admitted page LSN.

## Manifest block references

References to root routing, segment membership and free-space membership
blocks, and the root manifest's free-space checksum, name the referenced
frame's seal (bytes 44..48 of that frame). Validation decodes the block,
which verifies the seal, and compares the reference with the stored seal.
The independent offline readers (the integrity observer and the offline
verifier) apply the same rule and spend no second checksum pass on it.

## Root manifest

The root manifest payload is one layout: 680 bytes of fixed fields (including
the publication fields and the release custody head reference) followed by
the record anchor table. The anchor table is an 8-byte prefix (count and
reserved bytes) followed by `count` sorted 96-byte anchors; an empty table is
valid and is 8 bytes.

## WAL frame

A WAL segment is a sequence of WAL frames: an 88-byte header followed by the
payload. There is no footer.

| Offset | Bytes | Field |
| ---: | ---: | --- |
| 0 | 8 | magic `WRSTWAL1` |
| 8 | 2 | version `1` |
| 10 | 2 | header length, always 88 |
| 12 | 8 | segment id (nonzero) |
| 20 | 8 | segment generation (nonzero) |
| 28 | 8 | first LSN |
| 36 | 8 | end LSN (exclusive, greater than the first) |
| 44 | 8 | payload length (nonzero) |
| 52 | 32 | SHA-256 of the declared member identity |
| 84 | 4 | seal: CRC32C of `header[0..84] ‖ payload` |

The seal is written once, after every other header field is final, in one
CRC32C pass over the header bytes before it and the payload where it already
lies. No payload byte is hashed with SHA-256. A decoder checks the magic,
version, header length and exact frame length, then the seal, and only then
exposes the segment, generation, LSN and length fields; any covered bit flip
or truncation is refused. The frame's identity, which receipts and recovery
witnesses bind, is the SHA-256 of its 88-byte sealed header.

## Refusal of other envelopes

A durable frame whose magic is the retired pre-consolidation magic
`WRC5FRM\0` is refused as `DurableFrameDenial::UnsupportedStoreFormatVersion`
carrying its envelope schema, and integrity validation reports it on the
`StoreFormat` version axis. A frame with the current magic and any schema
other than those listed is refused as `UnsupportedSchema`. Any other magic is
`WrongMagic`.

A WAL frame whose magic is the retired pre-consolidation magic `WORTHWAL` is
refused as `WalFrameV1Denial::UnsupportedStoreFormatVersion` carrying its
version field, integrity validation reports it on the `StoreFormat` version
axis, and opening a Store whose WAL segment holds one fails with
`WalArtifactStoreDenial::UnsupportedStoreFormatVersion`. Any other WAL magic
is `WrongMagic`.

No refusal writes a byte: a decoder takes the bytes read-only, the page-LSN
stamp verifies the frame before it writes, and WAL reopen does not treat a
refused complete header as an interrupted tail to truncate.

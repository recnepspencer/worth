# Blob staging and reclamation

`BlobStagingGc.qnt` models one blob field on each of two branches. An allowed
attachment consumes an unexpired lease owned by the acting principal and
changes the selected field in the same transition. Fork and retirement change
the number of branches selecting each object. Snapshots and readers protect
objects independently of the branch count.

Run from this directory with Quint and Java installed.

```sh
quint typecheck BlobStagingGc.qnt
quint run BlobStagingGc.qnt --main=BlobStagingGcChecked --invariant=Safety --max-samples=1000 --max-steps=30
quint verify BlobStagingGc.qnt --main=BlobStagingGcChecked --invariant=Safety --backend=tlc
quint run BlobStagingGc.qnt --main=ReclaimsLiveReader --invariant=Safety --max-samples=5000 --max-steps=30 --seed=0x232d15e844af1ccc
quint run BlobStagingGc.qnt --main=KeepsAttachedLease --invariant=StageIsolation --max-samples=1000 --max-steps=30 --seed=0x232d15e844af1ccc
```

`ReclaimsLiveReader` removes the reader guard and violates `Safety` by
reclaiming an object that still has a live reader. `KeepsAttachedLease`
publishes the attachment without retiring its staging lease and violates
`StageIsolation`.

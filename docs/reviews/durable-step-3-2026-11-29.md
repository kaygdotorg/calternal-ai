# Step 3 durable backend

[Forgejo #127](https://git.kayg.org/kayg/calternal-ai/issues/127)

- Batch writes store their exact deliveries in the publication transaction.
  Append writes store them with the existing durable append intent. Recovery
  either publishes the append and its deliveries or discards the incomplete
  append. Capacity refusals happen before either intent is committed.
- Startup and the normal queue drain use the saved account, installation,
  run scope and ancestry. Revoked authority fails closed. A delivery can
  run twice. Named effect receipts keep its writes, state changes and nested
  calls from repeating a committed effect. The pending delivery protects
  those receipts from expiry. Six attempts use exponential
  back-off. A bounded ledger keeps the latest 128 failure records.
- The record ledger has eight columns. Opening the nine-column preview
  shape removes its redundant column. The run ID and harness come from
  the ledger-authenticated Markdown stamp. The rollback test uses a copy
  of a disposable ledger and runs the old positional SQLite insert.
- A run ID and its start receipt commit before launch. Podman reclaims the
  previous host's containers, so the new host stores a stopped outcome.
  It appends the notice and outcome in the same ledger transaction. A deleted
  or externally changed chat can prevent the notice. The stored outcome
  records that condition.
- Startup counts rows in both tables from the prior outbox and refuses to serve
  until the previous release has resolved them.

## Send request key

Before the first Send, save one `idempotency_key` with the qualified operation,
exact payload and exact slot selection. Keep that pending gesture across a lost
response, reconnect or page reload. Retry with the same key, operation, payload
and slot selection. A separate confirmed Send or run restart gets a new key.

## Append counts

A warm keyed append opens one item and reads zero item bytes. Admission does
two space directory lookups. The ledger reads the receipt and receipt
capacity. Observed append adds one queue capacity read. Collection filters
also read the record and viewer-state metadata needed to evaluate membership.
Publication stays at one FULL WAL commit and one file data sync. Finalization
uses a NORMAL WAL commit with automatic checkpoints disabled for this phase.
Each successful delivery reads its queue row and does two FULL commits, one
before worker entry and one for the acknowledgment. Callback effects use
their own storage path.

## Simplification opportunities

- Cache resolved observation selectors alongside installed worker registrations.
- Share one terminal run result between log replay and composer receipt replay.

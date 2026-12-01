# Chat follow-ups, 2026-12-01

[Forgejo issue #138](https://git.kayg.org/kayg/calternal-ai/issues/138) tracks verification.

- Reply steps use the existing bounded adapter decoder, session-fenced reply
  operation, and authenticated record append. One normalized step keeps its
  first UTF-16 text offset, final state and result, and reported size. A tool
  still open when a successful turn completes is stored as stopped.
- The Markdown record holds the ordered step list in a bounded comment. The
  nested list uses JSON so identifiers and UTF-8 descriptions round-trip
  within one line. User text follows the record separator and cannot supply
  the host's metadata. The record's seal and ledger hash cover the comment
  alongside its body. Record edits preserve tool data, moving steps before
  the body if its text changes. Deleting the reply removes its steps.
- The warm single-append path adds no file or ledger reads and no flushes.
  It retains the existing full WAL preparation, synced file append and final
  ledger transaction. A cold append still verifies the file once. Normal
  reads decode metadata during the existing verified record read and count
  it against the projection budget. The caps
  are 32 steps, 4 KiB encoded per step and 32 KiB total per reply. These cap
  both retained data and verification and delivery work.
- Approval reuses the stored role capabilities and the authoritative Owner
  relation. This restricts the existing `plugins.manage` capability for
  privileged bundles without a schema change. It rejects delegated callers.
  The final authority check runs inside the space lock before publication.
  Inspect reads the bounded bundle once and parses it once. Apply reads it
  once and uses the same snapshot for the probe and publication. The review
  fields come from the parsed declaration and share the existing bundle
  fingerprint. No extra content flushes are introduced by review.
- The description test failed on clean dev because `book` became a supported
  icon in `c9f1fe67`. The fixture now names a synthetic absent icon.

## Simplification opportunities

- The reply record replaces the browser's cache of finished run parts. The
  browser still decodes run logs for active replies. A typed live reply
  projection from the host could eventually eliminate the second decoder.
- The existing live socket sends an initial transcript in one frame capped
  at 2 MiB. Paginating the initial record snapshot would let it carry larger
  transcripts with bounded work per frame.

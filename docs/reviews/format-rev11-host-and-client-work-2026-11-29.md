# Format revision 11 host and client work · 2026-11-29

The [revision 11 proposal](../proposals/kind-and-collection-format-2026-11-24.md#23-typed-client-catalogue-and-review-coverage) defines the contract. The host lane owns compilation, projection, validation and admission. The client lane owns consumption and rendering on each supported platform. They share one fixture for each data shape below.

The dated morning decisions settle the civil clock, repeat lifecycle, access loss, sign-out and Owner approval for programs and outbound data. Drafts stay on the device unless the plugin binds state, per the coordinator's recorded default. Open product questions are marked below. The scope is the client contract. Reaction durability, preview rollback, account setup and runtime repeat rollover have separate work. [Morning decisions](../morning-2026-11-21.md#2026-11-29-the-owners-answers-to-the-morning-questions)

## Host lane checklist

- [ ] **H1. Compile and cache.** Retain ordered typed field, control, operation, page, row, column, view, sidebar, slot and fill nodes. Resolve all names and cross-plugin links at install. Validate role types, choice label grammar, board destinations and operation inputs, `open` membership, composer picker bindings, record links and the read-position key. Cache the compiled catalogue until a relevant definition changes. Replace string recovery in `crates/host/src/declarations/browser.rs` with serialization of those nodes.
- [ ] **H2. Project catalogue reach and availability.** Return the ordered model in §23.1 from `s.declarations`. Project available and reachable but unsupported nodes distinctly. Omit unauthorized data and references. Keep only the existing authorized runtime subset executable. Project the actual view types, column IDs and formula result types, collection and entry icons, and slot/filler names. Preserve choice code and label order and explicit empty arrays.
- [ ] **H3. Project navigation.** Resolve the profile strip and initial sidebar, collection and view for this viewer. Apply saved personal customization and the existing private sidebar copy rules, including an initial entry removed from that copy. Project qualified targets and dynamic entry bindings. Return the actual space name and available Share, search and panel capabilities. Enforce rights on each capability. Startup resume needs **Owner decision O1**.
- [ ] **H4. Project query and live rows.** Carry every typed group membership, stable group IDs, group keys and labels, declared view cells, ordered totals and typed values. Include all declared board lanes, including empty optional lanes, with their resolved moves and counts. Reuse the same projection for initial query and live updates. Prove the same record can appear in two groups and Boolean false, text false and empty stay distinct. Covers R4-7, R4-10 and R4-11.
- [ ] **H5. Use one typed value codec.** Put the same schema and exact wire values through declarations, query, detail, live, request parsing and coded inputs/results. Use schema-aware decimal conversion at the boundary. Preserve tag and list element types, choices, civil values and exact Money amounts. Carry typed literal defaults and contextual default descriptors. Apply the approved client civil date and zone context to equivalent query/live evaluation, including a day rollover. Preserve the existing grouped time-zone fields for calendar events. Rich recurrence editing needs **Owner decision O5**.
- [ ] **H6. Project and invoke actions.** Carry labels, icons, placements, ordered inputs, target bindings, prefill sources, body policy, version requirements and writable fields. Resolve implicit built-ins under existing rules. Emit viewer applicability for item and record actions using execution predicates. Validate again at dispatch and run declared assignments atomically with literal and computed values on the host. Bind item, record and version explicitly. Confirm an empty Add schema stays empty, a stale grouped write conflicts and Done sets both status and completion time. Covers R4-10, R4-11 and R4-13.
- [ ] **H7. Project pages and record data.** Preserve every page section and selected field in order, including repeated record sections and fields named `title`. Use verified and outside record variants. Batch authorized author resolution and quote previews within the existing read budgets. Return canonical links, bounded excerpts and caller-safe unavailable previews for stale links or inaccessible targets. Project per-record actions from the verified author, time window, declared condition and policy, including the existing own-record Trash rule. Covers R4-12 and R4-16. Rich transcript presentation needs **Owner decision O5**.
- [ ] **H8. Resolve composer gestures and read position.** Project exact operation IDs, composer target kind, text, quote and draft fields, and each explicit picker association. Keep selected filler authority tied to that composer call. Expose the one tracking state key and validate same-item anchors. Coalesce duplicate and older reports by ledger order. Keep manual bookmark writes independent. Covers R4-8 and R4-9. Persistent picks and bound-draft conflicts need **Owner decisions O2 and O3**.
- [ ] **H9. Expose gesture outcome and access loss.** Return replayable submission status, committed append and run identity from the existing gesture path. Prove replay of a lost response creates no second append or run. Carry subscription errors and explicit rights loss. Maintain Owner-only live admission until supported clients can clear access. Reuse the run ID for status and Stop. Terminal restart needs **Owner decision O4**.
- [ ] **H10. Prove the shared fixtures.** Exercise Chat with two composers, unrelated same-named operations and an unrelated picker. Exercise Reading List with exact table column order, a declared empty Add and a page with a displayed field named `title`. Exercise Tasks with a declared Done move, no-move lanes, typed groups, a civil schedule and stale grouped edit. Include nested typed lists, number `9007199254740993`, decimal Money, choice labels, three Boolean states, and date-only and floating/offset times. Test unverified records, missing applicability, unreadable quote targets and a manual bookmark that never advances on open.

## Client lane checklist

- [ ] **C1. Decode the typed catalogue.** Replace presentation and operation inference in `apps/web/src/host/format.ts` and equivalent clients. Share one decoder and typed action model across collection, item, composer, board and generated forms. Preserve qualified IDs, array order, nested schemas, exact decimals and the difference between absent, null, false and zero. Use available, unsupported and omitted states as projected.
- [ ] **C2. Open the declared space surfaces.** Use the resolved sidebar, collection and view when entering the space. Preserve qualified targets on navigation. Apply host-backed sidebar copies and strip customization. Draw declared icons and layouts, including the strip. Bind Share, search, panels and the space switcher to authorized surfaces. Startup resume needs **Owner decision O1**.
- [ ] **C3. Render rows, tables and boards.** Draw the declared title, subtitle, leading source, time and badge. Use the neutral title for missing title data. Preserve the declared badge name for accessibility. Draw the table's exact headers and cells in order. Draw every group membership using host IDs, and show all board lanes in schema order. Invoke the declared move with typed input and required version. Render the returned memberships. Richer badge and lane presentation needs **Owner decision O5**.
- [ ] **C4. Render ordered sections and record actions.** Render each declared page section and the selected record fields, in place. Use the host's quote preview and display author, even when the linked record is outside the loaded set. Offer Quote only for an active composer with a quote binding and a verified record with a canonical link and excerpt. Render outside records as their own variant. Offer no record action without explicit eligibility. Rich transcript presentation needs **Owner decision O5**.
- [ ] **C5. Build forms and invoke actions.** Use the per-type controls and wire values in the proposal. Retain exact decimals through editing and serialization. Distinguish optional Boolean empty, false and true. Use choice labels for display and codes for submission. Keep empty forms empty. Load detail before edits, prefill only bound values, and submit dirty inputs, an explicitly changed body and the loaded base as required. Use current applicability, the declared label/icon and the projected call binding for item and record actions. Leave an editable draft intact on conflict. Rich recurrence editing needs **Owner decision O5**.
- [ ] **C6. Bind composers, draft handling and read position.** Select a composer by qualified slot ID. Render that composer's associated picker with its declared label and filler labels. Submit its exact input binding, selected filler and original gesture key for replay. Separate pending submitted text and quote from the next draft. Clear the submitted draft after confirmed append. Report read progress only to the declared tracking key from a focused transcript at its visible end. Persistent picks and bound-draft conflicts need **Owner decisions O2 and O3**.
- [ ] **C7. Consume live outcomes and revocation.** Handle subscription errors and actual gesture/run state. Reconnect to an admitted run by ID and send Stop through the checked host route. Clear affected surfaces, records, previews, drafts and pending UI when access is revoked, and ignore late results for the revoked window. Preserve sign-out behavior. Terminal restart needs **Owner decision O4**.
- [ ] **C8. Prove the same fixtures in the normal entry points.** Test multiple composers and their own pickers, a replay after a lost response, a concurrent edit with body preserved, exact reversed table column order, a board transition with both effects, distinct group keys and a multi-group row. Test declared section order with and without records, outside and unreadable quotes, missing applicability, a manual bookmark and a working read-position key. Exercise client-specific controls, focus and accessibility in the platform renderers.

## Owner decisions

The coordinator owns escalation. These product choices remain open. The
checklists above can deliver the declared behavior without these options.

1. **O1. Resume a workspace.** Should opening a space later restore the
   person's last windows, or should it use the profile's initial
   target each time? For example, a person can leave a task open on
   a phone and return to it later. Resume adds per-device state and
   revalidation for every restored window. Profile entry gives a
   predictable starting point and needs no saved window state.
   Decide before adding session restoration. Recommend profile entry
   for revision 11 and scheduled resume work after its value is known.
2. **O2. Remember a selected filler.** Should a person's agent choice
   apply to the next gesture on this device or across devices? For
   example, remembering an external provider for a different chat
   could change where text is sent. Device memory is smaller and
   varies by device. Viewer state syncs the pick and needs explicit
   treatment of provider changes and revocation. Decide before
   persisting any new picker preference. Recommend keeping new
   selections scoped to the active composer and gesture until the
   external-provider behavior is approved.
3. **O3. Bound drafts edited on two devices.** If a laptop and phone
   edit the same Chat draft, should the host use last accepted edit
   or ask the person which text to keep? Last edit is cheaper and
   can lose unsubmitted text. Conflict recovery needs a revision
   check and a way to keep both texts long enough for recovery.
   Decide before enabling concurrent cross-device editing. Recommend
   a revision check and recovery of the local edit because it
   preserves the person's text. The recorded local-versus-bound
   draft default still applies.
4. **O4. Start a new run after a terminal result.** A replay can
   finish the original send/start gesture. A confirmed stopped or
   failed run is a separate case. For example, after Stop, starting
   another provider run for the existing message may incur cost and
   send text outside again. An explicit new-run action requires new
   authorization and a new request key. Leaving the terminal result
   in place needs no new authority. Decide before offering a new
   run from a terminal record. Recommend a separately confirmed
   action if the owner wants restart.
5. **O5. Rich presentation policy.** Should plugins control badge
   visibility and spoken labels, transcript grouping and date
   headings, empty-lane copy, or a structured repeat editor?
   For example, Chat may want to suppress zero unread while Tasks
   needs zero as a valid count. A shared platform default is cheap.
   Per-plugin controls add vocabulary, localization and native
   parity work. Decide before expanding the presentation catalogue.
   Recommend the declared numeric badge, basic typed repeat input
   and ordered record and board data first. Add a shared
   declaration when a shipped surface needs it.

## Simplification opportunities

- Use one typed operation binding for forms, boards, menus, CLI and MCP.
- Keep one ordered page renderer. A transcript is a records section.
- Key grouping and cells by projected IDs. A renderer can drop its
  duplicate string parsing and membership indexing.

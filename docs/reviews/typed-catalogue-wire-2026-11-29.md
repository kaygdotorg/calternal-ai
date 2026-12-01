# Revision 11 host wire

The host compiles declarations during plugin installation. It sends the
ordered revision 11 catalogue in `s.declarations.result.catalogue`. The
root of that object contains `space` and `plugins`. An omitted node is
outside the caller's projection. An available node uses
`{"status":"available"}`. An unavailable node uses
`{"status":"unavailable","reason":"…"}`.

## Catalogue

Kinds and operations use qualified dotted IDs. Collections use
`plugin:collections/id`, sidebars use `plugin:sidebars/id` and slots
use `plugin:slot`. View IDs are scoped to their collection. The
column IDs are scoped to their view. A qualified collection ID is
also accepted by `s.query` and its live query subscription.

One excerpt from the catalogue response follows.

```json
{
  "catalogue": {
    "space": {"id":"418a0090-d869-4a9e-a0b9-cc43f833e8e6"},
    "plugins": [{
      "id":"reading",
      "name":"Reading List",
      "icon":"book",
      "kinds": [],
      "collections": [{
        "id":"reading:collections/all",
        "title":"All",
        "icon":"book",
        "sources":[{"type":"kind","id":"reading.links"}],
        "sort":[],
        "views":[{
          "id":"table-1",
          "type":"table",
          "columns":[
            {"id":"c1","label":"due","valueType":{"type":"date"},"source":{"type":"field","id":"due"}},
            {"id":"c2","label":"title","valueType":{"type":"text"},"source":{"type":"field","id":"title"}}
          ],
          "availability":{"status":"available"}
        }],
        "grouping":null,
        "totals":[],
        "namedTotals":[],
        "availability":{"status":"available"}
      }],
      "sidebars":[],
      "slots":[],
      "fills":[]
    }]
  }
}
```

Keep the top-level legacy `space` UUID and `plugins` array until the
browser switches to `catalogue`. The legacy array contains keyed
`kinds`, `collections`, `sidebars`, `slots`, `fills`,
`fields`, `records`, `state`, `operations` and `inputs`;
unqualified IDs, row strings and view column strings; and the old
operation form, assignment shortcuts and slot target fields. Remove
that envelope with the old collection ID spelling once the client
no longer uses them.

## Typed values

A row from `s.query` or `s.read` carries its stored values in `values`,
formula output in `computedValues`, and per-viewer values in
`stateValues`. Live rows and record-window metadata use the same
fields. A record's `values` uses its record schema. A result with a
dynamic schema includes a type and value discriminator. Fixed schemas
supply the type outside the value. Numbers are decimal strings, including
numbers inside lists. Money uses an exact amount and currency string.

An optional `clock` object on a query, detail read or live query
subscription carries the client date and IANA zone. Query and detail
share the same evaluation clock. Live windows use the viewer’s saved
zone when its local day changes. Declared defaults use `{"type":"literal","value":false}` or
`{"type":"context","source":"today"}`.

```json
{
  "id":"f72c5864-e8ca-4509-b9f1-9e8e2d21008b",
  "kind":"exact.samples",
  "version":2,
  "values":{
    "exact":"9007199254740993",
    "money":"12.5 EUR",
    "nested":[["9007199254740993","0.125"]],
    "tags":["work/now"],
    "date":"2026-11-29",
    "floating":"2026-11-29T09:00:00",
    "instant":"2026-11-29T09:00:00-05:00",
    "enabled":false,
    "word":"false"
  },
  "computedValues":{"shown":"2026-11-29"},
  "stateValues":{}
}
```

Remove the legacy row and record `fields`, row `computed` and row
`state` projections after the browser reads the typed fields. Stop
accepting JSON numbers for a typed Number input once old callers send
decimal strings.

## Actions

Each action uses a qualified ID, declared presentation, ordered inputs
and an invocation binding. A `write` action below goes through
`s.write` and uses the `perform` change. A state action uses
`s.state` with `op: "perform"`. A coded action uses the existing exact
coded call envelope, with the operation ID in `call`. A built-in
edit's `loaded` base comes from the detail already loaded by the form.
`required` means omission is a conflict.

```json
{
  "id":"calternal-tasks.tasks.done",
  "label":"Done",
  "icon":"check",
  "placements":["swipe","primary"],
  "scope":"item",
  "inputs":[],
  "invocation":{
    "transport":"s.write",
    "route":"perform",
    "operation":"calternal-tasks.tasks.done",
    "kind":null,
    "item":"item",
    "record":null,
    "body":null,
    "base":"none",
    "writable":["status","completed"]
  },
  "availability":{"status":"available"}
}
```

Use `creationApplicability` on a query page and `applicability` on
a row to decide whether to present an action. For example, a completed
task can return `{"calternal-tasks.tasks.done":{"allowed":false}}`.
Dispatch checks the current data again. The original row `when` is
temporary for the old browser.

## Query and live views

Query results and live rows carry the same group IDs, view cells and
board memberships. `grouping` includes every current group and uses a
typed key. `rows[].groupIds` holds all memberships for that row.
`boards` uses the catalogue lane IDs and order. Each lane has its
current count and declared move if it has one. `orderedTotals`
preserves declaration order, including named and direct totals.

```json
{
  "grouping":[
    {"id":"group-a…","key":{"type":"yes/no","value":false},"label":"No","count":1,"totals":[]},
    {"id":"group-b…","key":{"type":"text","value":"false"},"label":"false","count":1,"totals":[]}
  ],
  "rows":[{
    "groupIds":["group-a…","group-b…"],
    "cells":{"table-1":{"c1":"2026-11-29","c2":"false"}},
    "laneIds":{"board-1":"lane-1"}
  }],
  "boards":[{
    "id":"board-1",
    "lanes":[
      {"id":"lane-1","key":false,"label":"No","count":1,"move":null},
      {"id":"lane-2","key":true,"label":"Yes","count":0,"move":null},
      {"id":"lane-3","key":null,"label":"Empty","count":0,"move":null}
    ]
  }],
  "orderedTotals":[{"id":"total-1","type":"aggregate","function":"count","field":null,"value":"1"}]
}
```

The previous `groups`, `rows[].groups`, `totals`, `namedTotals`
and `namedTotalErrors` remain for the browser during its transition.

## Pages and records

An ordered page section has a kind-scoped ID, such as `section-2`.
Repeated record sections remain separate. Each record carries its own
ordered-section previews by ID, plus its canonical link, readable
author, bounded excerpt and checked record actions.

```json
{
  "type":"verified",
  "item":"f72c5864-e8ca-4509-b9f1-9e8e2d21008b",
  "anchor":"123456789ABCDEFG",
  "at":1795942800000,
  "writer":{"type":"person","account":"p_…","name":"Owner"},
  "displayAuthor":"Owner",
  "body":"A response",
  "values":{},
  "canonicalLink":"[Record](<Records/Second.md#^123456789ABCDEFG>)",
  "excerpt":"A response",
  "applicability":{"transcript.entries.remove record":{"allowed":true}},
  "quotePreviews":{"section-2":{"status":"unavailable"}}
}
```

An outside record's typed fields are `{"type":"outside","displayId":"…"}`.
Its legacy `anchor`, `author`, `writer`, `at`, `fields` and
`body` remain temporarily for the browser. A missing or unreadable
quote returns `{"status":"unavailable"}` without content or target
identity.

## Composer selection and viewer state

A typed client sends the qualified composer slot in `slot_selection.slot`.
The host selects a filler from that composer's explicitly bound picker.
The call route must match the composer's exact operation. A composer
without a picker can submit using the bound operation alone.
A typed composer sends a canonical record link in its declared quote input.
The current browser sends a bare anchor. The host resolves it against
the target item's verified records and passes the canonical link to the
operation. The legacy record `fields` expose same-item quotes by anchor.
Drop these browser-specific translations when the client switches.

```json
{
  "call":"calternal-chat.chats.send",
  "input":{"item":"f72c5864-e8ca-4509-b9f1-9e8e2d21008b","text":"Hello"},
  "idempotency_key":"send-1",
  "slot_selection":{"slot":"calternal-chat:composer","filler":"calternal-chat-claude-code"}
}
```

A bound draft uses `s.state` with `op:"set"`, the item and key, the
new text or null, and `base` from `stateRevisions` or a state read.
A successful write returns `value` and `revision`. A conflict leaves
the device's text intact. Initial revision is zero.

Send a verified anchor to the declared read-position key with the same
state-set route. The host accepts an advance in the item's ledger
order. A duplicate or older report returns the current `value` and
`advanced:false`. Manual anchor keys use ordinary state writes.

Remove the legacy local picker spelling and synthetic read-position
assignment from the old browser projection after the client switches.

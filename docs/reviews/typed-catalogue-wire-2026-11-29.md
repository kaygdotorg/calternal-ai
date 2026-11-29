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

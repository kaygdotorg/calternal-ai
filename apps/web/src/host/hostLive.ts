/**
 * Live WebSocket subscription manager for `HostApp`: query subscriptions,
 * item record subscriptions, and deduplicated `s.read` detail loading.
 */
import type { StripItem } from "@calternal/canvas-shell";
import { LiveClient, readItem, type ConnectionState } from "./client";
import type {
  CollectionDecl,
  ItemDetail,
  KindDecl,
  LiveItemMetadata,
  PluginDecl,
  QueryWindowResult,
  RecordData,
  RowData,
  SessionInfo,
} from "./types";

/** Look up a collection declaration by its qualified `plugin.collection` ID. */
export function findCollection(plugins: PluginDecl[], qualified: string): CollectionDecl | null {
  const [pid, cid] = qualified.split(".");
  return plugins.find((p) => p.id === pid)?.collections[cid!] ?? null;
}

/** Look up a kind declaration by its qualified `plugin.kind` ID. */
export function findKind(plugins: PluginDecl[], qualified: string): KindDecl | null {
  const [pid, kid] = qualified.split(".");
  return plugins.find((p) => p.id === pid)?.kinds[kid!] ?? null;
}

/** Pick the default collection to open for `plugin` from its primary sidebar. */
export function defaultCollectionFor(plugins: PluginDecl[], plugin: PluginDecl): CollectionDecl | null {
  const sb = Object.values(plugin.sidebars)[0];
  const entry =
    sb?.entries.find(
      (e) => e.type === "collection" && e.collection && plugin.collections[e.collection.split(".")[1]!]?.views[0]?.type === "list",
    ) ?? sb?.entries.find((e) => e.type === "collection");
  return entry?.collection ? findCollection(plugins, entry.collection) : Object.values(plugin.collections)[0] ?? null;
}

/** Build the ordered app/custom sidebar strip items according to `stripOrder`. */
export function buildStripItems(
  appPlugins: PluginDecl[],
  customSidebars: { id: string; name: string }[],
  stripOrder: string[],
): StripItem[] {
  const base: StripItem[] = [
    ...appPlugins.map((p) => ({ id: p.id, name: p.name, icon: p.icon || "apps" })),
    ...customSidebars.map((c) => ({ id: c.id, name: c.name, icon: "sidebar" })),
  ];
  if (!stripOrder.length) return base;
  const byId = new Map(base.map((x) => [x.id, x]));
  const ordered: StripItem[] = [];
  for (const id of stripOrder) {
    const it = byId.get(id);
    if (it) { ordered.push(it); byId.delete(id); }
  }
  return [...ordered, ...byId.values()];
}

/**
 * The collections the screen shows: those in the sidebar of the active app and of every app with an item open, and every open collection. The host bounds live subscriptions per account, across all of a
 * person's tabs and devices, so nothing else is subscribed.
 */
export function shownCollections(
  plugins: PluginDecl[],
  active: PluginDecl | null,
  windows: { kind: string; ref: string }[],
  items: Record<string, RowData>,
): Set<string> {
  const apps = new Set<PluginDecl>(active ? [active] : []);
  const shown = new Set<string>();
  for (const w of windows) {
    if (w.kind === "collection") shown.add(w.ref);
    if (w.kind !== "item") continue;
    const owner = plugins.find((p) => p.id === items[w.ref]?.kind.split(".")[0]);
    if (owner) apps.add(owner);
  }
  for (const app of apps) {
    for (const entry of Object.values(app.sidebars)[0]?.entries ?? []) {
      if (entry.collection) shown.add(entry.collection);
    }
  }
  return shown;
}

/** Reactive store hooks passed into [`createLiveSubscriptions`]. */
export interface LiveSubHost {
  getSession: () => SessionInfo | null;
  onState: (state: ConnectionState) => void;
  getItems: () => Record<string, RowData>;
  setItems: (next: Record<string, RowData>) => void;
  getDetails: () => Record<string, ItemDetail>;
  setDetails: (next: Record<string, ItemDetail>) => void;
  getRecords: () => Record<string, RecordData[]>;
  setRecords: (next: Record<string, RecordData[]>) => void;
  getItemErrors: () => Record<string, string>;
  setItemErrors: (next: Record<string, string>) => void;
  getCollectionResults: () => Record<string, QueryWindowResult>;
  setCollectionResults: (next: Record<string, QueryWindowResult>) => void;
  getCollectionErrors: () => Record<string, string>;
  setCollectionErrors: (next: Record<string, string>) => void;
  onRecordsUpdated: (itemId: string, recs: RecordData[]) => void;
  onItemInvalidated: (itemId: string) => void;
}

/** Controller managing active WebSocket query/record subscriptions and detail refreshes. */
export interface LiveSubscriptions {
  connect: (session: SessionInfo) => LiveClient;
  getClient: () => LiveClient | null;
  subscribeCollection: (cid: string, search?: string) => void;
  /** Subscribes the collections newly in `shown`, each with its search words, and drops the rest; their last rows stay. */
  syncCollections: (shown: Set<string>, search: Record<string, string>) => void;
  syncOpenRecordItems: (openRecordIds: Set<string>) => void;
  refreshItemDetail: (itemId: string, expectedVersion?: number) => void;
  clearDetailInFlight: (itemId: string) => void;
  cleanup: () => void;
}

/** Create a live subscription controller bound to `HostApp`'s reactive state. */
export function createLiveSubscriptions(h: LiveSubHost): LiveSubscriptions {
  let live: LiveClient | null = null;
  const querySubs = new Map<string, () => void>();
  const itemSubs = new Map<string, () => void>();
  const detailInFlight = new Map<string, number>();

  function applyLiveMeta(itemId: string, meta: LiveItemMetadata) {
    const items = h.getItems();
    const existing = items[itemId];
    if (existing) {
      h.setItems({
        ...items,
        [itemId]: {
          ...existing,
          version: meta.version,
          fields: meta.fields,
          computed: meta.computed,
          state: meta.state,
          when: meta.when,
        },
      });
    }
  }

  function clearItemError(itemId: string) {
    const errs = h.getItemErrors();
    if (itemId in errs) {
      const next = { ...errs };
      delete next[itemId];
      h.setItemErrors(next);
    }
  }

  function ensureItemSubscribed(itemId: string) {
    if (!live || itemSubs.has(itemId)) return;
    const unsub = live.subscribeRecords(itemId, {
      onSnapshot: (recs, meta) => {
        clearItemError(itemId);
        h.setRecords({ ...h.getRecords(), [itemId]: recs });
        applyLiveMeta(itemId, meta);
        h.onRecordsUpdated(itemId, recs);
      },
      onDelta: (recs, meta) => {
        clearItemError(itemId);
        const cur = h.getRecords()[itemId] ?? [];
        let next = cur;
        if (recs.length) {
          const seen = new Set(cur.map((r) => r.anchor));
          const fresh = recs.filter((r) => !seen.has(r.anchor));
          if (fresh.length) {
            next = [...cur, ...fresh];
            h.setRecords({ ...h.getRecords(), [itemId]: next });
          }
        }
        applyLiveMeta(itemId, meta);
        h.onRecordsUpdated(itemId, next);
      },
      onAppend: (rec, version) => {
        const cur = h.getRecords()[itemId] ?? [];
        const next = cur.some((r) => r.anchor === rec.anchor) ? cur : [...cur, rec];
        if (next !== cur) h.setRecords({ ...h.getRecords(), [itemId]: next });
        const items = h.getItems();
        const existing = items[itemId];
        if (existing) h.setItems({ ...items, [itemId]: { ...existing, version } });
        h.onRecordsUpdated(itemId, next);
      },
      onItemChange: (meta) => applyLiveMeta(itemId, meta),
      onError: (_code, message) => {
        const nextRecs = { ...h.getRecords() };
        delete nextRecs[itemId];
        h.setRecords(nextRecs);
        h.onItemInvalidated(itemId);
        h.setItemErrors({ ...h.getItemErrors(), [itemId]: message || "This item is no longer available." });
      },
    });
    itemSubs.set(itemId, unsub);
  }

  function connect(session: SessionInfo): LiveClient {
    live = new LiveClient(session, h.onState);
    return live;
  }

  function subscribeCollection(cid: string, search = "") {
    if (!live) return;
    const prev = querySubs.get(cid);
    if (prev) prev();
    const spec = search.trim() ? { collection: cid, search: search.trim() } : { collection: cid };
    const unsub = live.subscribeQuery(
      spec,
      (res) => {
        const errs = h.getCollectionErrors();
        if (cid in errs) {
          const nextErr = { ...errs };
          delete nextErr[cid];
          h.setCollectionErrors(nextErr);
        }
        h.setCollectionResults({ ...h.getCollectionResults(), [cid]: res });
        const nextItems = { ...h.getItems() };
        for (const r of res.rows) nextItems[r.id] = r;
        h.setItems(nextItems);
      },
      (_code, message) => {
        const nextResults = { ...h.getCollectionResults() };
        delete nextResults[cid];
        h.setCollectionResults(nextResults);
        h.setCollectionErrors({ ...h.getCollectionErrors(), [cid]: message || "Could not load this collection." });
      },
    );
    querySubs.set(cid, unsub);
  }

  function syncCollections(shown: Set<string>, search: Record<string, string>) {
    for (const [cid, unsub] of querySubs) {
      if (!shown.has(cid)) {
        unsub();
        querySubs.delete(cid);
      }
    }
    for (const cid of shown) if (!querySubs.has(cid)) subscribeCollection(cid, search[cid] ?? "");
  }

  function syncOpenRecordItems(openRecordIds: Set<string>) {
    for (const id of openRecordIds) ensureItemSubscribed(id);
    for (const [id, unsub] of itemSubs) {
      if (!openRecordIds.has(id)) {
        unsub();
        itemSubs.delete(id);
      }
    }
  }

  function refreshItemDetail(itemId: string, expectedVersion?: number) {
    const session = h.getSession();
    if (!session) return;
    const reqVersion = expectedVersion ?? h.getItems()[itemId]?.version ?? -1;
    if (detailInFlight.get(itemId) === reqVersion) return;
    detailInFlight.set(itemId, reqVersion);
    void readItem(session, itemId)
      .then((detail) => {
        if (detailInFlight.get(itemId) === reqVersion) detailInFlight.delete(itemId);
        h.setDetails({ ...h.getDetails(), [itemId]: detail });
        clearItemError(itemId);
      })
      .catch((err) => {
        if (detailInFlight.get(itemId) === reqVersion) detailInFlight.delete(itemId);
        h.setItemErrors({
          ...h.getItemErrors(),
          [itemId]: err instanceof Error ? err.message : "Could not load item.",
        });
      });
  }

  function clearDetailInFlight(itemId: string) {
    detailInFlight.delete(itemId);
  }

  function cleanup() {
    detailInFlight.clear();
    h.setItemErrors({});
    h.setCollectionErrors({});
    h.setDetails({});
    h.setCollectionResults({});
    for (const unsub of itemSubs.values()) unsub();
    itemSubs.clear();
    for (const unsub of querySubs.values()) unsub();
    querySubs.clear();
    live?.close();
    live = null;
  }

  return {
    connect,
    getClient: () => live,
    subscribeCollection,
    syncCollections,
    syncOpenRecordItems,
    refreshItemDetail,
    clearDetailInFlight,
    cleanup,
  };
}

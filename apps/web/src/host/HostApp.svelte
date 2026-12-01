<script lang="ts">
  /**
   * Declaration-driven host entry in `apps/web`, mounted on the shared mockup shell
   * (`@calternal/canvas-shell`: `Canvas`, `Sidebar`, `AppStrip`, `Grip`, `Windows`,
   * `layout`, `watchNewWindow`, and `rows.css`).
   *
   * Live subscriptions live in `hostLive.ts`, run controls in `hostRuns.ts`,
   * sheet builders/write actions in `hostSheets.ts`, and window bodies in `HostWindowBody.svelte`.
   * Zero custom shell markup or CSS; zero hardcoded plugin, kind, or field names.
   */
  import { onDestroy, onMount, untrack } from "svelte";
  import { applyScheme, currentScheme, Grip, toast, Toasts, type MenuItem, type ReplyPart } from "@calternal/ui";
  import {
    AppStrip,
    Canvas,
    createWindows,
    layout,
    Sidebar,
    watchNewWindow,
    WIDTHS,
    type StripItem,
  } from "@calternal/canvas-shell";
  import "@calternal/canvas-shell/rows.css";
  import Backdrop from "../shell/Backdrop.svelte";
  import { createApprovals } from "./approvals.svelte";
  import {
    fetchDeclarations,
    hasPendingLogout,
    readItem,
    sessionStatus,
    signOutHost,
    subscribeAuthChannel,
    type ConnectionState,
  } from "./client";
  import { kindHasRecords, type DerivedAction } from "./format";
  import HostApproval from "./HostApproval.svelte";
  import HostFormSheet from "./HostFormSheet.svelte";
  import {
    buildStripItems,
    createLiveSubscriptions,
    defaultCollectionFor,
    findCollection,
    findKind,
    shownCollections,
  } from "./hostLive";
  import { createRunController, type ItemRunState, type PendingSend } from "./hostRuns";
  import {
    buildAddSheet,
    buildEditItemSheet,
    buildEditRecordSheet,
    buildRemoveItemSheet,
    buildRemoveRecordSheet,
    moveItemField,
    runItemAction,
    type SheetConfig,
  } from "./hostSheets";
  import HostSidebar from "./HostSidebar.svelte";
  import HostSignIn from "./HostSignIn.svelte";
  import HostWindowBody from "./HostWindowBody.svelte";
  import { createWindowChrome } from "./hostWindows";
  import { loadLastOpenItem, saveLastOpenItem } from "./runs";
  import type {
    ItemDetail,
    KindDecl,
    PluginDecl,
    QueryWindowResult,
    RecordData,
    RowData,
    SessionInfo,
    SidebarDecl,
    SpaceDeclarations,
  } from "./types";

  let checkingSession = $state(true);
  let needsSetup = $state(false);
  let pendingLogout = $state(hasPendingLogout());
  let session = $state<SessionInfo | null>(null);
  let declarations = $state<SpaceDeclarations | null>(null);
  let loadError = $state("");
  let liveState = $state<ConnectionState>("closed");
  let scheme = $state<"light" | "dark">(currentScheme());

  let width = $state(typeof innerWidth !== "undefined" ? innerWidth : 1280);
  const narrow = $derived(width < 720);
  let pushed = $state(false);
  const hidden = $derived(!narrow && !layout.leftOpen);

  let activePluginId = $state<string | null>(null);
  let selectedCollectionId = $state<string | null>(null);
  let customSidebars = $state<{ id: string; name: string }[]>([]);
  let stripOrder = $state<string[]>([]);
  let collectionResults = $state<Record<string, QueryWindowResult>>({});
  let collectionSearch = $state<Record<string, string>>({});
  let collectionErrors = $state<Record<string, string>>({});
  let itemsById = $state<Record<string, RowData>>({});
  let itemDetails = $state<Record<string, ItemDetail>>({});
  let recordsByItem = $state<Record<string, RecordData[]>>({});
  let itemErrors = $state<Record<string, string>>({});
  let runsByItem = $state<Record<string, ItemRunState>>({});
  let pendingSends = $state<PendingSend[]>([]);
  let entryKeys = $state<Record<string, string>>({});
  let replyParts = $state<Record<string, ReplyPart[]>>({});
  let sheet = $state<SheetConfig | null>(null);

  const collectionRows = $derived<Record<string, RowData[]>>(
    Object.fromEntries(Object.entries(collectionResults).map(([k, v]) => [k, v.rows])),
  );

  const wins = createWindows((itemId) => {
    const row = itemsById[itemId];
    return row ? row.kind.split(".")[0] : undefined;
  });

  let unsubAuthChannel: (() => void) | null = null;

  const plugins = $derived<PluginDecl[]>(declarations?.plugins ?? []);
  const appPlugins = $derived(plugins.filter((p) => Object.keys(p.sidebars).length > 0));
  const activePlugin = $derived<PluginDecl | null>(
    appPlugins.find((p) => p.id === activePluginId) ?? appPlugins[0] ?? null,
  );
  const activeSidebar = $derived<SidebarDecl | null>(
    activePlugin ? Object.values(activePlugin.sidebars)[0] ?? null : null,
  );

  const liveSubs = createLiveSubscriptions({
    getSession: () => session,
    onState: (st) => (liveState = st),
    getItems: () => itemsById,
    setItems: (next) => (itemsById = next),
    getDetails: () => itemDetails,
    setDetails: (next) => (itemDetails = next),
    getRecords: () => recordsByItem,
    setRecords: (next) => (recordsByItem = next),
    getItemErrors: () => itemErrors,
    setItemErrors: (next) => (itemErrors = next),
    getCollectionResults: () => collectionResults,
    setCollectionResults: (next) => (collectionResults = next),
    getCollectionErrors: () => collectionErrors,
    setCollectionErrors: (next) => (collectionErrors = next),
    onRecordsUpdated: (itemId, recs) => runCtrl.onRecords(itemId, recs),
    onItemInvalidated: (itemId) => runCtrl.clearItemRun(itemId),
  });

  const runCtrl = createRunController({
    getSession: () => session,
    getLive: () => liveSubs.getClient(),
    getPlugins: () => plugins,
    getRuns: () => runsByItem,
    setRuns: (next) => (runsByItem = next),
    getPending: () => pendingSends,
    setPending: (next) => (pendingSends = next),
    getEntryKeys: () => entryKeys,
    setEntryKeys: (next) => (entryKeys = next),
    getReplyParts: () => replyParts,
    setReplyParts: (next) => (replyParts = next),
    getRecords: (itemId) => recordsByItem[itemId] ?? [],
  });

  const stripItems = $derived<StripItem[]>(buildStripItems(appPlugins, customSidebars, stripOrder));
  const sidebarTitle = $derived(
    activePluginId
      ? (stripItems.find((x) => x.id === activePluginId)?.name ?? "calternal")
      : "calternal",
  );

  const approvals = createApprovals({ getSession: () => session, getPlugins: () => plugins });

  const lookupCollection = (qualified: string) => findCollection(plugins, qualified);
  const lookupKind = (qualified: string) => findKind(plugins, qualified);

  $effect(() => {
    if (!declarations) return;
    const shown = shownCollections(plugins, activePlugin, wins.list, itemsById);
    untrack(() => liveSubs.syncCollections(shown, collectionSearch));
  });

  $effect(() => {
    const openRecordIds = new Set<string>();
    for (const w of wins.list) {
      const id = w.kind === "item" ? w.ref : w.kind === "app" ? w.sel : null;
      if (!id) continue;
      const row = itemsById[id];
      const kind = row ? lookupKind(row.kind) : null;
      if (kind && !kindHasRecords(kind)) {
        if (!itemDetails[id] || itemDetails[id]!.version !== row?.version) {
          liveSubs.refreshItemDetail(id, row?.version);
        }
      } else {
        openRecordIds.add(id);
      }
    }
    liveSubs.syncOpenRecordItems(openRecordIds);
  });

  function cleanupLive() {
    approvals.clear();
    runCtrl.cleanup();
    collectionSearch = {};
    liveSubs.cleanup();
  }

  function setCollectionSearch(cid: string, query: string) {
    collectionSearch = { ...collectionSearch, [cid]: query };
    liveSubs.subscribeCollection(cid, query);
  }

  async function bootSession(s: SessionInfo) {
    cleanupLive();
    loadError = "";
    try {
      const decl = await fetchDeclarations(s);
      const live = liveSubs.connect(s);
      (window as unknown as Record<string, unknown>).__hostLive = {
        forceReconnect: () => live.forceReconnect(),
        state: () => liveState,
      };
      // The item that was open before a reload; one that is gone leaves the first app's list.
      const savedOpen = loadLastOpenItem(s.space);
      const saved = savedOpen ? await readItem(s, savedOpen).catch(() => null) : null;
      declarations = decl;
      void approvals.load();
      const firstPlugin = decl.plugins.find((p) => Object.keys(p.sidebars).length > 0) ?? decl.plugins[0] ?? null;
      activePluginId = saved?.kind.split(".")[0] ?? firstPlugin?.id ?? null;

      if (saved) {
        const { body: _body, records: _records, ...row } = saved;
        itemsById = { ...itemsById, [row.id]: row };
        wins.navigate("item", row.id);
        pushed = true;
        runCtrl.restorePersistedRunForItem(row.id);
      } else if (firstPlugin) {
        const defCol = defaultCollectionFor(decl.plugins, firstPlugin);
        if (defCol) wins.navigate("collection", defCol.qualified);
      }
    } catch (err) {
      loadError = err instanceof Error ? err.message : "Could not connect to host.";
    }
  }

  function openItem(row: RowData, collectionId?: string) {
    itemsById = { ...itemsById, [row.id]: row };
    selectedCollectionId = collectionId ?? null;
    if (session) saveLastOpenItem(session.space, row.id);
    if (wins.focused?.kind === "collection") wins.navigate("item", row.id);
    else wins.openItemById(row.id);
    pushed = true;
    runCtrl.restorePersistedRunForItem(row.id);
  }

  function openCollection(cid: string) {
    if (session) saveLastOpenItem(session.space, null);
    wins.navigate("collection", cid);
    pushed = true;
  }

  function selectStrip(id: string | null) {
    activePluginId = id;
    if (!id) {
      if (wins.focused?.kind === "app") wins.close(wins.focused.id);
      return;
    }
    const p = appPlugins.find((x) => x.id === id);
    if (p) {
      const defCol = defaultCollectionFor(plugins, p);
      if (defCol) wins.navigate("collection", defCol.qualified);
      else wins.navigate("app", p.id);
    }
  }

  function placeStrip(id: string, index: number) {
    const ids = stripItems.map((x) => x.id);
    const from = ids.indexOf(id);
    if (from < 0) return;
    ids.splice(from, 1);
    ids.splice(Math.max(0, Math.min(ids.length, index)), 0, id);
    stripOrder = ids;
  }
  const moveStrip = (id: string, by: number) => placeStrip(id, stripItems.map((x) => x.id).indexOf(id) + by);
  const addCustomSidebar = (name: string) => {
    const id = `sb-${Date.now().toString(36)}`;
    customSidebars = [...customSidebars, { id, name }];
    return id;
  };
  function closeRemovedItem(itemId: string) {
    const w = wins.list.find((x) => x.kind === "item" && x.ref === itemId);
    if (w) wins.close(w.id);
    if (session) saveLastOpenItem(session.space, null);
  }
  function openAddSheet(kind: KindDecl) {
    if (!session) return;
    sheet = buildAddSheet(session, kind, (created) => kindHasRecords(kind) && openItem(created));
  }
  function openEditItemSheet(row: RowData, detail: ItemDetail | null, kind: KindDecl) {
    if (!session || !detail || detail.version !== row.version) return;
    sheet = buildEditItemSheet(session, row, detail, kind, () => {
      liveSubs.clearDetailInFlight(row.id);
      liveSubs.refreshItemDetail(row.id);
    });
  }
  const openRemoveItemSheet = (row: RowData, kind: KindDecl) => {
    if (session) sheet = buildRemoveItemSheet(session, row, kind, () => closeRemovedItem(row.id));
  };
  const handleMoveField = (row: RowData, field: string, value: string | boolean | null) => {
    if (session) void moveItemField(session, row, lookupKind(row.kind), field, value);
  };
  const handleAction = (row: RowData, action: DerivedAction) => {
    if (session) void runItemAction(session, row, action, (cfg) => (sheet = cfg), () => closeRemovedItem(row.id));
  };

  const chrome = createWindowChrome({
    getItems: () => itemsById,
    getPlugins: () => plugins,
    onAction: (row, action) => handleAction(row, action),
  });

  async function approved(name: string) {
    const current = session;
    approvals.close();
    if (!current) return;
    toast(`${name} is approved`);
    const next = await fetchDeclarations(current).catch(() => null);
    if (session !== current) return;
    if (next) declarations = next;
    else toast(`Reload the page to use ${name}`);
    await approvals.load();
  }

  function toggleScheme() {
    scheme = scheme === "dark" ? "light" : "dark";
    applyScheme(scheme);
  }

  function resetToSignedOut() {
    cleanupLive();
    wins.clear();
    session = null;
    declarations = null;
    collectionResults = {};
    itemsById = {};
    recordsByItem = {};
    needsSetup = false;
    pushed = false;
  }

  async function handleSignOut() {
    cleanupLive();
    const { offline } = await signOutHost();
    pendingLogout = offline;
    resetToSignedOut();
  }

  const accountItems = $derived<MenuItem[]>([
    { id: "scheme", label: scheme === "dark" ? "Light appearance" : "Dark appearance", icon: scheme === "dark" ? "sun" : "moon" },
    { id: "out", label: "Sign out", icon: "signout", danger: true },
  ]);
  const spaceItems = $derived<MenuItem[]>([
    { id: "personal", label: "Personal", sub: "Only you", icon: "folder", checked: true },
  ]);

  onMount(() => {
    const onResize = () => (width = innerWidth);
    addEventListener("resize", onResize);
    const onKey = (e: KeyboardEvent) => {
      if (e.metaKey && e.ctrlKey && e.code === "KeyS") {
        e.preventDefault();
        layout.leftOpen = !layout.leftOpen;
      }
    };
    addEventListener("keydown", onKey);
    const stopIntent = watchNewWindow(
      wins,
      (id) => (activePluginId = id),
      () => !narrow && !!session,
      (id) => id in itemsById,
    );

    const qScheme = new URLSearchParams(location.search).get("scheme");
    if (qScheme === "dark" || qScheme === "light") {
      scheme = qScheme;
      applyScheme(qScheme);
    }

    unsubAuthChannel = subscribeAuthChannel(() => resetToSignedOut());

    void sessionStatus()
      .then((status) => {
        needsSetup = status.setup;
        pendingLogout = hasPendingLogout();
        if (status.session) {
          session = status.session;
          return bootSession(status.session);
        }
      })
      .catch((err) => {
        loadError = err instanceof Error ? err.message : "Could not reach host.";
      })
      .finally(() => {
        checkingSession = false;
      });

    return () => {
      removeEventListener("resize", onResize);
      removeEventListener("keydown", onKey);
      stopIntent();
      unsubAuthChannel?.();
    };
  });

  onDestroy(() => cleanupLive());
</script>

<Backdrop />
<Toasts bottom={24} />

{#if checkingSession}
  <main class="boot-wait" aria-busy="true" aria-label="Loading">
    <p class="mark">calternal</p>
  </main>
{:else if !session}
  <HostSignIn
    {needsSetup}
    {pendingLogout}
    onsignedin={(s) => {
      needsSetup = false;
      pendingLogout = false;
      session = s;
      void bootSession(s);
    }}
  />
{:else}
  <div
    class="shell"
    class:narrow
    class:closed={hidden}
    data-shell
    data-pushed={pushed}
    data-live={liveState}
    style:--sw={hidden ? undefined : `${layout.left}px`}
  >
    <aside class="side" inert={hidden}>
      <Sidebar
        title={sidebarTitle}
        home={sidebarTitle === "calternal"}
        onhome={() => { activePluginId = null; wins.clear(); }}
        {narrow}
        cursive={true}
        accountName={session.name}
        {accountItems}
        onAccountPick={(id) => { if (id === "scheme") toggleScheme(); else if (id === "out") void handleSignOut(); }}
        spaceName="Personal"
        {spaceItems}
        onsearch={() => {}}
      >
        {#snippet body()}
          {#if activeSidebar && activePlugin}
            <HostSidebar
              sidebar={activeSidebar}
              collections={activePlugin.collections}
              kinds={activePlugin.kinds}
              rowsByCollection={collectionRows}
              selectedItemId={wins.selected}
              {selectedCollectionId}
              {narrow}
              onopenItem={openItem}
              onopenCollection={openCollection}
              onadd={openAddSheet}
            />
          {/if}
        {/snippet}
      </Sidebar>
    </aside>

    {#if !narrow && !hidden}
      <Grip
        label="Resize the sidebar"
        min={WIDTHS.left.min}
        max={WIDTHS.left.max}
        now={layout.left}
        style="left: calc(var(--sw) - var(--s-7) / 2 - 2px)"
        onmove={(e) => layout.setWidth("left", e.clientX - 4)}
        onkey={(e) => {
          const d = e.shiftKey ? 64 : 16;
          let w = layout.left;
          if (e.key === "ArrowRight") w += d;
          else if (e.key === "ArrowLeft") w -= d;
          else if (e.key === "Home") w = WIDTHS.left.min;
          else if (e.key === "End") w = WIDTHS.left.max;
          else if (e.key === "Enter") { layout.setWidth("left", null); e.preventDefault(); return; }
          else return;
          e.preventDefault();
          layout.setWidth("left", w);
        }}
        onreset={() => layout.setWidth("left", null)}
      />
    {/if}

    <main class="mid" data-dock="show">
      {#if loadError}
        <p class="err" role="alert">{loadError}</p>
      {:else}
        <Canvas
          {wins}
          titleOf={chrome.title}
          extraMenu={chrome.extraMenu}
          onMenuPick={chrome.pick}
          {narrow}
          sidebarHidden={hidden}
          onsidebar={() => (layout.leftOpen = true)}
          onback={() => (pushed = false)}
          loneWidth="100%"
        >
          {#snippet renderBody(w)}
            {#if session}
              <HostWindowBody
                win={w}
                {session}
              {plugins}
              selectedId={wins.selected}
              {collectionResults}
              {collectionSearch}
              {collectionErrors}
              {itemsById}
              {itemDetails}
              {recordsByItem}
              {itemErrors}
              {runsByItem}
              {pendingSends}
              {entryKeys}
              {replyParts}
              reviews={approvals.waiting}
              onreview={approvals.show}
              findCollection={lookupCollection}
              findKind={lookupKind}
              onsearch={setCollectionSearch}
              onopen={openItem}
              onadd={openAddSheet}
              onaction={handleAction}
              onmoveField={handleMoveField}
              oneditItem={openEditItemSheet}
              onremoveItem={openRemoveItemSheet}
              onsend={(row, kind, body, quote, filler, key) => runCtrl.sendRecord(row, kind, body, quote, filler, key)}
              onstoprun={(id) => runCtrl.stopActiveRun(id)}
              onretryrun={(id) => runCtrl.retryRunStart(id)}
              ondismissrun={(id) => runCtrl.clearItemRun(id)}
                oneditRecord={(id, rec) => session && (sheet = buildEditRecordSheet(session, id, rec))}
                onremoveRecord={(id, rec) => session && (sheet = buildRemoveRecordSheet(session, id, rec))}
              />
            {/if}
          {/snippet}
        </Canvas>
      {/if}
      {#if !narrow}
        <AppStrip
          items={stripItems}
          current={activePluginId}
          onselect={selectStrip}
          onplace={placeStrip}
          onmove={moveStrip}
          onadd={addCustomSidebar}
        />
      {/if}
    </main>

    {#if narrow && !pushed}
      <AppStrip
        items={stripItems}
        current={activePluginId}
        onselect={selectStrip}
        onplace={placeStrip}
        onmove={moveStrip}
        onadd={addCustomSidebar}
        narrow
      />
    {/if}
  </div>

  {#if approvals.open}
    <HostApproval
      {session}
      plugin={approvals.open}
      onapproved={(name) => void approved(name)}
      onclose={() => {
        approvals.close();
        void approvals.load();
      }}
    />
  {/if}

  {#if sheet}
    <HostFormSheet
      title={sheet.title}
      submitLabel={sheet.submitLabel}
      fields={sheet.fields}
      omitEmptyOptional={sheet.omitEmptyOptional}
      confirmText={sheet.confirmText}
      danger={sheet.danger}
      onsubmit={sheet.onsubmit}
      onclose={() => (sheet = null)}
    />
  {/if}
{/if}

<style>
  .boot-wait { min-height: 100dvh; display: grid; place-content: center; position: relative; z-index: 1; }
  .mark { font-family: var(--wm-font, var(--font-ui)); font-size: var(--text-title); font-weight: var(--strong-weight); color: var(--ink); margin: 0; }
  .err { margin: auto; padding: var(--s-6); color: var(--danger); }

  /* Exact shell grid from apps/mockup/src/App.svelte */
  .shell { position: fixed; inset: 0; z-index: 1; display: grid; grid-template-columns: var(--sw, 19rem) minmax(0, 1fr); gap: var(--s-3); padding: var(--s-3) var(--s-3) var(--s-3) 0; box-sizing: border-box; transition: grid-template-columns var(--dur-slow) var(--ease-out); }
  .shell.closed { grid-template-columns: 0 minmax(0, 1fr); padding-left: var(--s-3); }
  .shell.closed .side { opacity: 0; translate: -2rem 0; }
  .side { --ink-2: var(--l-ink2, currentcolor); --ink-3: var(--l-ink3, currentcolor); min-width: 0; min-height: 0; overflow: hidden; transition: opacity var(--dur-base) var(--ease-out), translate var(--dur-slow) var(--ease-out); }
  .mid { --ink-2: var(--c-ink2, currentcolor); --ink-3: var(--c-ink3, currentcolor); position: relative; min-width: 0; min-height: 0; display: block; --dock-space: calc(var(--tb-h) + var(--s-5) + var(--s-5) - var(--s-3)); box-sizing: border-box; }
  .shell:not(.narrow) .mid { margin-block: calc(var(--s-3) * -1); padding-bottom: var(--dock-space); transition: padding-bottom var(--dur-morph) var(--ease-morph); }
  .narrow { display: block; padding: 0; }
  .narrow .side, .narrow .mid { position: absolute; inset: 0; transition: translate var(--dur-slow) var(--ease-out); }
  .narrow .mid { padding: var(--s-3); box-sizing: border-box; translate: 100% 0; }
  .narrow[data-pushed="true"] .mid { translate: 0 0; }
  .narrow[data-pushed="true"] .side { translate: -20% 0; opacity: 0; visibility: hidden; transition: translate var(--dur-slow) var(--ease-out), opacity var(--dur-slow) var(--ease-out), visibility 0s linear var(--dur-slow); }
</style>

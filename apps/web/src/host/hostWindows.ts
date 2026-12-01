/** What a `Canvas` window of the host shows in its chrome: its title and, for an item, the operations in its menu. */
import type { Win } from "@calternal/canvas-shell";
import type { MenuItem } from "@calternal/ui";
import { itemMenuActions, rowTitle, type DerivedAction } from "./format";
import { findCollection, findKind } from "./hostLive";
import type { PluginDecl, RowData } from "./types";

/** The state the window chrome reads, and what an operation picked from a menu does. */
export interface WindowChromeHost {
  getItems: () => Record<string, RowData>;
  getPlugins: () => PluginDecl[];
  onAction: (row: RowData, action: DerivedAction) => void;
}

/** Title, extra menu and menu handling for the host's windows. */
export function createWindowChrome(h: WindowChromeHost) {
  /** An item window's row and the actions its kind offers on it, or nothing. */
  function itemActions(w: Win): { row: RowData; actions: DerivedAction[] } | null {
    if (w.kind !== "item") return null;
    const row = h.getItems()[w.ref];
    const kind = row ? findKind(h.getPlugins(), row.kind) : null;
    return row && kind ? { row, actions: itemMenuActions(row, kind) } : null;
  }
  return {
    title(w: Win): string {
      if (w.kind === "collection") return findCollection(h.getPlugins(), w.ref)?.title ?? "";
      if (w.kind === "item") {
        const row = h.getItems()[w.ref];
        return row ? rowTitle(row, findKind(h.getPlugins(), row.kind) ?? undefined) : "";
      }
      return h.getPlugins().find((p) => p.id === w.ref)?.name ?? "";
    },
    extraMenu(w: Win): MenuItem[] {
      return (itemActions(w)?.actions ?? []).map((a) => ({ id: `op:${a.id}`, label: a.label, danger: a.danger }));
    },
    pick(w: Win, id: string): void {
      const found = itemActions(w);
      const action = found?.actions.find((a) => `op:${a.id}` === id);
      if (found && action) h.onAction(found.row, action);
    },
  };
}

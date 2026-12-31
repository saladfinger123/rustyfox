import type { FolderIdRedirect, PinnedSidebarItem, RecentPaletteItem } from "../types";

function dedupStrings(list: string[]): string[] {
  const out: string[] = [];
  const seen = new Set<string>();
  for (const item of list) {
    if (!item || seen.has(item)) continue;
    seen.add(item);
    out.push(item);
  }
  return out;
}

export function buildFolderRedirectMap(redirects: FolderIdRedirect[]): Record<string, string> {
  const raw: Record<string, string> = {};
  for (const r of redirects) {
    if (r.old_folder_id && r.new_folder_id && r.old_folder_id !== r.new_folder_id) {
      raw[r.old_folder_id] = r.new_folder_id;
    }
  }
  // Flatten chains defensively (with cycle guard)
  const resolved: Record<string, string> = {};
  for (const oldId of Object.keys(raw)) {
    let cur = raw[oldId];
    const visited = new Set<string>([oldId]);
    while (cur && raw[cur] && !visited.has(cur)) {
      visited.add(cur);
      cur = raw[cur];
    }
    if (cur && cur !== oldId) {
      resolved[oldId] = cur;
    }
  }
  return resolved;
}

export function remapFolderId(folderId: string, map: Record<string, string>): string {
  return map[folderId] ?? folderId;
}

export function remapFolderIdMapRecords(
  prev: Record<string, string[]>,
  map: Record<string, string>,
): { next: Record<string, string[]>; changed: boolean } {
  let changed = false;
  const next: Record<string, string[]> = {};
  for (const [acctId, list] of Object.entries(prev)) {
    const mapped = dedupStrings(list.map((id) => remapFolderId(id, map)));
    if (mapped.length !== list.length || mapped.some((id, idx) => id !== list[idx])) {
      changed = true;
    }
    next[acctId] = mapped;
  }
  return { next: changed ? next : prev, changed };
}

export function remapPinnedItems(
  prev: PinnedSidebarItem[],
  map: Record<string, string>,
): { next: PinnedSidebarItem[]; changed: boolean } {
  let changed = false;
  const seen = new Set<string>();
  const out: PinnedSidebarItem[] = [];
  for (const item of prev) {
    if (item.kind === "folder") {
      const nextFolderId = remapFolderId(item.folderId, map);
      if (nextFolderId !== item.folderId) changed = true;
      const key = `folder:${item.accountId}:${nextFolderId}`;
      if (seen.has(key)) {
        changed = true;
        continue;
      }
      seen.add(key);
      out.push(nextFolderId === item.folderId ? item : { ...item, folderId: nextFolderId });
    } else {
      const key = item.kind === "view" ? `view:${item.id}` : `label:${item.labelId}`;
      if (seen.has(key)) {
        changed = true;
        continue;
      }
      seen.add(key);
      out.push(item);
    }
  }
  return { next: changed ? out : prev, changed };
}

/**
 * Rewrite all persisted `localStorage` entries referencing merged legacy folder IDs.
 * Covers `rf.recentMoveFolders`, `rf.folderManualOrders`, `rf.hiddenFolderIds`,
 * `rf.pinnedItems`, and `rf.recentPaletteItems`.
 */
export function applyFolderIdRedirectsToLocalStorage(
  redirects: FolderIdRedirect[],
): { changed: boolean; map: Record<string, string> } {
  const map = buildFolderRedirectMap(redirects);
  if (Object.keys(map).length === 0) {
    return { changed: false, map };
  }
  let anyChanged = false;
  try {
    // 1. rf.recentMoveFolders: string[]
    const rawRecentMove = localStorage.getItem("rf.recentMoveFolders");
    if (rawRecentMove) {
      const parsed: unknown = JSON.parse(rawRecentMove);
      if (Array.isArray(parsed)) {
        const list = parsed.filter((x): x is string => typeof x === "string" && x.length > 0);
        const mapped = dedupStrings(list.map((id) => remapFolderId(id, map)));
        if (mapped.length !== list.length || mapped.some((id, idx) => id !== list[idx])) {
          localStorage.setItem("rf.recentMoveFolders", JSON.stringify(mapped));
          anyChanged = true;
        }
      }
    }

    // 2. rf.folderManualOrders & 3. rf.hiddenFolderIds: Record<string, string[]>
    for (const key of ["rf.folderManualOrders", "rf.hiddenFolderIds"] as const) {
      const raw = localStorage.getItem(key);
      if (!raw) continue;
      const parsed: unknown = JSON.parse(raw);
      if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
        const rec: Record<string, string[]> = {};
        for (const [k, v] of Object.entries(parsed as Record<string, unknown>)) {
          if (Array.isArray(v)) {
            rec[k] = v.filter((x): x is string => typeof x === "string" && x.length > 0);
          }
        }
        const { next, changed } = remapFolderIdMapRecords(rec, map);
        if (changed) {
          localStorage.setItem(key, JSON.stringify(next));
          anyChanged = true;
        }
      }
    }

    // 4. rf.pinnedItems: PinnedSidebarItem[]
    const rawPinned = localStorage.getItem("rf.pinnedItems");
    if (rawPinned) {
      const parsed: unknown = JSON.parse(rawPinned);
      if (Array.isArray(parsed)) {
        const { next, changed } = remapPinnedItems(parsed as PinnedSidebarItem[], map);
        if (changed) {
          localStorage.setItem("rf.pinnedItems", JSON.stringify(next));
          anyChanged = true;
        }
      }
    }

    // 5. rf.recentPaletteItems: RecentPaletteItem[]
    const rawPalette = localStorage.getItem("rf.recentPaletteItems");
    if (rawPalette) {
      const parsed: unknown = JSON.parse(rawPalette);
      if (Array.isArray(parsed)) {
        let paletteChanged = false;
        const next = (parsed as RecentPaletteItem[]).map((item) => {
          if (item && item.kind === "mail" && typeof item.folderId === "string") {
            const nextFid = remapFolderId(item.folderId, map);
            if (nextFid !== item.folderId) {
              paletteChanged = true;
              return { ...item, folderId: nextFid };
            }
          }
          return item;
        });
        if (paletteChanged) {
          localStorage.setItem("rf.recentPaletteItems", JSON.stringify(next));
          anyChanged = true;
        }
      }
    }
  } catch {
    // Ignore storage/parse errors defensively
  }
  return { changed: anyChanged, map };
}

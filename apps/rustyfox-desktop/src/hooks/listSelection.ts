export interface ListItemEntry {
  /** Primary message ID representing this row (latest_message.id in thread mode, msg.id in flat mode). */
  key: string;
  /** All message IDs targeted when this row is acted upon (thread.message_ids or [msg.id]). */
  ids: string[];
}

export interface ListSelectionState {
  /** Keyboard-focused and reading-pane-active message ID. */
  activeId: string | null;
  /** Explicitly multi-selected message IDs for bulk actions. */
  selectedIds: Set<string>;
  /** Row key marking the fixed end of Shift-range selection. */
  anchorId: string | null;
  /** True when user opted into selecting all matching messages across unloaded pages on the backend. */
  allMatchingSelected: boolean;
}

export function createSelectionState(activeId: string | null = null): ListSelectionState {
  return {
    activeId,
    selectedIds: new Set<string>(),
    anchorId: activeId,
    allMatchingSelected: false,
  };
}

export function hasMultiSelection(state: ListSelectionState): boolean {
  return state.selectedIds.size > 0 || state.allMatchingSelected;
}

export function findRowIndex(items: readonly ListItemEntry[], id: string | null): number {
  if (!id || items.length === 0) return -1;
  const exact = items.findIndex((item) => item.key === id);
  if (exact >= 0) return exact;
  return items.findIndex((item) => item.ids.includes(id));
}

function clampIndex(index: number, len: number): number {
  if (len <= 0) return -1;
  return Math.max(0, Math.min(len - 1, index));
}

/** Plain click, ArrowUp/ArrowDown, J/K, Home/End, PageUp/PageDown: move active and clear multi-selection. */
export function selectSingleRow(
  state: ListSelectionState,
  items: readonly ListItemEntry[],
  targetIndex: number,
): ListSelectionState {
  if (items.length === 0) return state;
  const idx = clampIndex(targetIndex, items.length);
  const key = items[idx].key;
  return {
    activeId: key,
    selectedIds: new Set<string>(),
    anchorId: key,
    allMatchingSelected: false,
  };
}

export function moveActiveByDelta(
  state: ListSelectionState,
  items: readonly ListItemEntry[],
  delta: number,
): ListSelectionState {
  if (items.length === 0) return state;
  const curIdx = findRowIndex(items, state.activeId);
  const nextIdx = curIdx < 0 ? (delta >= 0 ? 0 : items.length - 1) : clampIndex(curIdx + delta, items.length);
  return selectSingleRow(state, items, nextIdx);
}

export function moveActiveToEdge(
  state: ListSelectionState,
  items: readonly ListItemEntry[],
  edge: "start" | "end",
): ListSelectionState {
  if (items.length === 0) return state;
  return selectSingleRow(state, items, edge === "start" ? 0 : items.length - 1);
}

/**
 * Ctrl+Click or Checkbox click: toggle this row's IDs in selectedIds.
 * Starting from an empty selection does NOT implicitly add activeId.
 */
export function toggleRowSelection(
  state: ListSelectionState,
  items: readonly ListItemEntry[],
  targetIndex: number,
): ListSelectionState {
  if (items.length === 0 || targetIndex < 0 || targetIndex >= items.length) return state;
  const row = items[targetIndex];
  const nextSelected = new Set(state.selectedIds);
  const allPresent = row.ids.length > 0 && row.ids.every((id) => nextSelected.has(id));
  if (allPresent) {
    for (const id of row.ids) nextSelected.delete(id);
  } else {
    for (const id of row.ids) nextSelected.add(id);
  }
  return {
    activeId: state.activeId,
    selectedIds: nextSelected,
    anchorId: row.key,
    allMatchingSelected: false,
  };
}

/** Shift+Click / Shift+Arrow / Shift+Home / Shift+End: extend range from anchor to targetIndex. */
export function extendRangeSelection(
  state: ListSelectionState,
  items: readonly ListItemEntry[],
  targetIndex: number,
): ListSelectionState {
  if (items.length === 0) return state;
  const clampedTarget = clampIndex(targetIndex, items.length);
  let anchorIdx = findRowIndex(items, state.anchorId);
  if (anchorIdx < 0) anchorIdx = findRowIndex(items, state.activeId);
  if (anchorIdx < 0) anchorIdx = clampedTarget;

  const start = Math.min(anchorIdx, clampedTarget);
  const end = Math.max(anchorIdx, clampedTarget);
  const nextSelected = new Set<string>();
  for (let i = start; i <= end; i += 1) {
    for (const id of items[i].ids) {
      nextSelected.add(id);
    }
  }
  return {
    activeId: items[clampedTarget].key,
    selectedIds: nextSelected,
    anchorId: items[anchorIdx].key,
    allMatchingSelected: false,
  };
}

export function extendRangeByDelta(
  state: ListSelectionState,
  items: readonly ListItemEntry[],
  delta: number,
): ListSelectionState {
  if (items.length === 0) return state;
  const curIdx = findRowIndex(items, state.activeId);
  const nextIdx = curIdx < 0 ? (delta >= 0 ? 0 : items.length - 1) : clampIndex(curIdx + delta, items.length);
  return extendRangeSelection(state, items, nextIdx);
}

/** Ctrl+A: select all loaded items (does not ship unloaded backend IDs). */
export function selectAllLoaded(
  state: ListSelectionState,
  items: readonly ListItemEntry[],
): ListSelectionState {
  if (items.length === 0) return state;
  const nextSelected = new Set<string>();
  for (const item of items) {
    for (const id of item.ids) {
      nextSelected.add(id);
    }
  }
  const activeId = state.activeId ?? items[0].key;
  return {
    activeId,
    selectedIds: nextSelected,
    anchorId: state.anchorId ?? activeId,
    allMatchingSelected: false,
  };
}

/** Escalate selection to all messages matching the current backend query. */
export function selectAllMatching(
  state: ListSelectionState,
  items: readonly ListItemEntry[],
): ListSelectionState {
  const loaded = selectAllLoaded(state, items);
  return {
    ...loaded,
    allMatchingSelected: true,
  };
}

/** Esc or Cancel: clear multi-selection while keeping activeId intact. */
export function clearMultiSelection(state: ListSelectionState): ListSelectionState {
  if (state.selectedIds.size === 0 && !state.allMatchingSelected) return state;
  return {
    ...state,
    selectedIds: new Set<string>(),
    allMatchingSelected: false,
  };
}

/** Resolve target IDs for Delete / Archive / Star / Label actions. */
export function resolveActionTargetIds(
  state: ListSelectionState,
  items: readonly ListItemEntry[],
): string[] {
  if (state.selectedIds.size > 0) {
    return Array.from(state.selectedIds);
  }
  if (!state.activeId) return [];
  const idx = findRowIndex(items, state.activeId);
  if (idx >= 0) {
    return [...items[idx].ids];
  }
  return [state.activeId];
}

export function isRowSelected(selectedIds: ReadonlySet<string>, row: ListItemEntry): boolean {
  return row.ids.length > 0 && row.ids.every((id) => selectedIds.has(id));
}

export function countLoadedIds(items: readonly ListItemEntry[]): number {
  let count = 0;
  for (const item of items) count += item.ids.length;
  return count;
}

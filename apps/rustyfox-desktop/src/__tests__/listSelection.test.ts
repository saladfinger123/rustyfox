import { describe, expect, it } from "vitest";
import {
  clearMultiSelection,
  createSelectionState,
  extendRangeByDelta,
  extendRangeSelection,
  hasMultiSelection,
  moveActiveByDelta,
  moveActiveToEdge,
  resolveActionTargetIds,
  selectAllLoaded,
  selectAllMatching,
  selectSingleRow,
  toggleRowSelection,
  type ListItemEntry,
} from "../hooks/listSelection";

const FLAT_ITEMS: ListItemEntry[] = [
  { key: "m1", ids: ["m1"] },
  { key: "m2", ids: ["m2"] },
  { key: "m3", ids: ["m3"] },
  { key: "m4", ids: ["m4"] },
  { key: "m5", ids: ["m5"] },
];

const THREAD_ITEMS: ListItemEntry[] = [
  { key: "m1", ids: ["m1", "m1b"] },
  { key: "m2", ids: ["m2"] },
  { key: "m3", ids: ["m3", "m3b", "m3c"] },
];

describe("listSelection pure model (B1)", () => {
  it("moves active on click and ArrowDown, clearing multi-selection", () => {
    let st = createSelectionState("m1");
    // Click row 3 (index 2), then ArrowDown twice -> active must be row 5 (index 4).
    st = selectSingleRow(st, FLAT_ITEMS, 2);
    expect(st.activeId).toBe("m3");
    st = moveActiveByDelta(st, FLAT_ITEMS, 1);
    st = moveActiveByDelta(st, FLAT_ITEMS, 1);
    expect(st.activeId).toBe("m5");
    expect(st.selectedIds.size).toBe(0);
    expect(resolveActionTargetIds(st, FLAT_ITEMS)).toEqual(["m5"]);
  });

  it("does NOT implicitly include activeId when starting multi-selection via checkbox/Ctrl+click", () => {
    let st = createSelectionState("m2");
    // Active is m2; check m1 -> selectedIds must contain ONLY m1, not m2.
    st = toggleRowSelection(st, FLAT_ITEMS, 0);
    expect(Array.from(st.selectedIds)).toEqual(["m1"]);
    expect(st.activeId).toBe("m2");
    expect(st.anchorId).toBe("m1");
    expect(hasMultiSelection(st)).toBe(true);
  });

  it("clears checked rows on plain click so Delete targets only the clicked row", () => {
    let st = createSelectionState("m1");
    // Check A (m1), then plain-click B (m2), then Delete -> must target ONLY B (m2).
    st = toggleRowSelection(st, FLAT_ITEMS, 0);
    expect(Array.from(st.selectedIds)).toEqual(["m1"]);
    st = selectSingleRow(st, FLAT_ITEMS, 1);
    expect(st.selectedIds.size).toBe(0);
    expect(st.activeId).toBe("m2");
    expect(resolveActionTargetIds(st, FLAT_ITEMS)).toEqual(["m2"]);
  });

  it("extends and contracts range around fixed anchor on Shift+Click and Shift+Arrow", () => {
    let st = selectSingleRow(createSelectionState(), FLAT_ITEMS, 1); // active=m2, anchor=m2
    st = extendRangeSelection(st, FLAT_ITEMS, 3); // m2..m4
    expect(Array.from(st.selectedIds)).toEqual(["m2", "m3", "m4"]);
    expect(st.activeId).toBe("m4");
    expect(st.anchorId).toBe("m2");

    // Shift+ArrowDown -> m2..m5
    st = extendRangeByDelta(st, FLAT_ITEMS, 1);
    expect(Array.from(st.selectedIds)).toEqual(["m2", "m3", "m4", "m5"]);
    expect(st.activeId).toBe("m5");
    expect(st.anchorId).toBe("m2");

    // Shift+ArrowUp -> contracts back to m2..m4
    st = extendRangeByDelta(st, FLAT_ITEMS, -1);
    expect(Array.from(st.selectedIds)).toEqual(["m2", "m3", "m4"]);
    expect(st.activeId).toBe("m4");
  });

  it("supports Home/End, PageUp/PageDown, Ctrl+A, Select All Matching, and Esc clear", () => {
    let st = selectSingleRow(createSelectionState(), FLAT_ITEMS, 2);
    st = moveActiveToEdge(st, FLAT_ITEMS, "start");
    expect(st.activeId).toBe("m1");
    st = moveActiveToEdge(st, FLAT_ITEMS, "end");
    expect(st.activeId).toBe("m5");
    st = moveActiveByDelta(st, FLAT_ITEMS, -10);
    expect(st.activeId).toBe("m1");

    st = selectAllLoaded(st, FLAT_ITEMS);
    expect(st.selectedIds.size).toBe(5);
    expect(st.allMatchingSelected).toBe(false);

    st = selectAllMatching(st, FLAT_ITEMS);
    expect(st.allMatchingSelected).toBe(true);
    expect(hasMultiSelection(st)).toBe(true);

    st = clearMultiSelection(st);
    expect(st.selectedIds.size).toBe(0);
    expect(st.allMatchingSelected).toBe(false);
    expect(st.activeId).toBe("m1");
  });

  it("handles conversation thread rows by expanding all member message IDs", () => {
    let st = selectSingleRow(createSelectionState(), THREAD_ITEMS, 0);
    expect(resolveActionTargetIds(st, THREAD_ITEMS)).toEqual(["m1", "m1b"]);

    st = toggleRowSelection(st, THREAD_ITEMS, 2);
    expect(Array.from(st.selectedIds)).toEqual(["m3", "m3b", "m3c"]);
    st = toggleRowSelection(st, THREAD_ITEMS, 2);
    expect(st.selectedIds.size).toBe(0);
  });
});

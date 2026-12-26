import { describe, expect, it, vi } from "vitest";
import { MAX_UNDO_STACK_SIZE, UNDO_TOAST_DURATION_MS, UndoStack } from "../hooks/undoStack";

describe("UndoStack (B3)", () => {
  it("pushes, pops LIFO, removes by id without double-execution, and enforces cap", async () => {
    const stack = new UndoStack();
    const calls: string[] = [];

    stack.push({ id: "u1", label: "Archive", undo: async () => { calls.push("u1"); } });
    stack.push({ id: "u2", label: "Star", undo: async () => { calls.push("u2"); } });
    stack.push({ id: "u3", label: "Mark Read", undo: async () => { calls.push("u3"); } });

    expect(stack.size()).toBe(3);
    expect(stack.peek()?.id).toBe("u3");

    // Clicking toast button removes specific entry so Ctrl+Z never runs it twice.
    const taken = stack.takeById("u2");
    expect(taken?.id).toBe("u2");
    await taken!.undo();
    expect(stack.takeById("u2")).toBeNull();

    // Ctrl+Z pops latest remaining (u3), then u1.
    const top1 = stack.popLatest();
    await top1!.undo();
    const top2 = stack.popLatest();
    await top2!.undo();
    expect(stack.popLatest()).toBeNull();
    expect(calls).toEqual(["u2", "u3", "u1"]);

    // Enforce max stack size.
    for (let i = 0; i < MAX_UNDO_STACK_SIZE + 5; i += 1) {
      stack.push({ id: `cap_${i}`, label: `op ${i}`, undo: vi.fn().mockResolvedValue(undefined) });
    }
    expect(stack.size()).toBe(MAX_UNDO_STACK_SIZE);
    expect(stack.peek()?.id).toBe(`cap_${MAX_UNDO_STACK_SIZE + 4}`);
    expect(UNDO_TOAST_DURATION_MS).toBeGreaterThanOrEqual(8000);
  });
});

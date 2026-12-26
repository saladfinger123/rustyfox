export interface UndoEntry {
  id: string;
  label: string;
  toastId?: string | number;
  undo: () => Promise<void>;
}

export const MAX_UNDO_STACK_SIZE = 30;
export const UNDO_TOAST_DURATION_MS = 8000;

export class UndoStack {
  private entries: UndoEntry[] = [];

  push(entry: UndoEntry): void {
    this.entries.push(entry);
    if (this.entries.length > MAX_UNDO_STACK_SIZE) {
      this.entries.splice(0, this.entries.length - MAX_UNDO_STACK_SIZE);
    }
  }

  popLatest(): UndoEntry | null {
    return this.entries.pop() ?? null;
  }

  takeById(id: string): UndoEntry | null {
    const idx = this.entries.findIndex((e) => e.id === id);
    if (idx < 0) return null;
    const [entry] = this.entries.splice(idx, 1);
    return entry ?? null;
  }

  peek(): UndoEntry | null {
    return this.entries.length > 0 ? this.entries[this.entries.length - 1] : null;
  }

  size(): number {
    return this.entries.length;
  }

  clear(): void {
    this.entries = [];
  }
}

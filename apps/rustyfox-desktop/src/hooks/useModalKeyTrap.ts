import { useEffect, useRef } from "react";
import type React from "react";

export const MODAL_FOCUSABLE_SELECTOR =
  'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

// Module-level stack of active modals so stacked dialogs (e.g. an MCP approval modal
// appearing above an open ConfirmDialog) route Escape and Tab strictly to the topmost modal.
const modalStack: symbol[] = [];

export interface UseModalKeyTrapOptions {
  active: boolean;
  containerRef: React.RefObject<HTMLElement | null>;
  onEscape: () => void;
  focusableSelector?: string;
}

export function useModalKeyTrap({
  active,
  containerRef,
  onEscape,
  focusableSelector = MODAL_FOCUSABLE_SELECTOR,
}: UseModalKeyTrapOptions): void {
  const onEscapeRef = useRef(onEscape);
  onEscapeRef.current = onEscape;
  const selectorRef = useRef(focusableSelector);
  selectorRef.current = focusableSelector;

  useEffect(() => {
    if (!active) return;
    const token = Symbol("modal-key-trap");
    modalStack.push(token);

    const onWinKeyDown = (e: KeyboardEvent) => {
      if (modalStack[modalStack.length - 1] !== token) return;
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopImmediatePropagation();
        onEscapeRef.current();
        return;
      }
      if (e.key === "Tab") {
        const box = containerRef.current;
        if (!box) return;
        const focusables = Array.from(box.querySelectorAll<HTMLElement>(selectorRef.current));
        if (focusables.length === 0) {
          e.preventDefault();
          return;
        }
        const first = focusables[0];
        const last = focusables[focusables.length - 1];
        const activeEl = document.activeElement as HTMLElement | null;
        if (!activeEl || !box.contains(activeEl)) {
          e.preventDefault();
          (e.shiftKey ? last : first).focus();
        } else if (e.shiftKey && (activeEl === first || activeEl === box)) {
          e.preventDefault();
          last.focus();
        } else if (!e.shiftKey && activeEl === last) {
          e.preventDefault();
          first.focus();
        }
      }
    };

    window.addEventListener("keydown", onWinKeyDown, true);
    return () => {
      window.removeEventListener("keydown", onWinKeyDown, true);
      const idx = modalStack.lastIndexOf(token);
      if (idx >= 0) modalStack.splice(idx, 1);
    };
  }, [active, containerRef]);
}

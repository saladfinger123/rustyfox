import { useCallback, useEffect, useRef, useState } from "react";

export interface UseAnchoredPopoverOptions {
  open: boolean;
  onClose: () => void;
  menuWidth: number;
  menuHeight: number;
  align?: "left" | "right";
  keyboardNavigation?: boolean;
}

const MENU_ITEM_SELECTOR =
  '[role="menuitem"]:not(:disabled), [role="menuitemcheckbox"]:not(:disabled)';

export function useAnchoredPopover({
  open,
  onClose,
  menuWidth,
  menuHeight,
  align = "left",
  keyboardNavigation = false,
}: UseAnchoredPopoverOptions) {
  const wrapRef = useRef<HTMLDivElement | null>(null);
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const menuRef = useRef<HTMLDivElement | null>(null);
  const [pos, setPos] = useState<{ x: number; y: number } | null>(null);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;

  const closeAndFocusTrigger = useCallback(() => {
    onCloseRef.current();
    triggerRef.current?.focus();
  }, []);

  useEffect(() => {
    if (!open) {
      setPos(null);
      return;
    }

    const updatePos = () => {
      if (!wrapRef.current) return;
      const rect = wrapRef.current.getBoundingClientRect();
      const measuredW = menuRef.current?.offsetWidth || menuWidth;
      const measuredH = menuRef.current?.offsetHeight || menuHeight;
      const rawX = align === "right" ? rect.right - measuredW : rect.left;
      const x = Math.max(8, Math.min(rawX, window.innerWidth - measuredW - 8));
      const y =
        rect.bottom + 4 + measuredH <= window.innerHeight
          ? rect.bottom + 4
          : Math.max(8, rect.top - measuredH - 4);
      setPos({ x, y });
    };

    updatePos();
    const rafId = window.requestAnimationFrame(() => {
      updatePos();
      if (keyboardNavigation && menuRef.current) {
        const first = menuRef.current.querySelector<HTMLElement>(MENU_ITEM_SELECTOR);
        first?.focus();
      }
    });

    const onMouseDown = (e: MouseEvent) => {
      const target = e.target as Node;
      if (wrapRef.current?.contains(target) || menuRef.current?.contains(target)) {
        return;
      }
      onCloseRef.current();
    };

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.isComposing || e.keyCode === 229) return;
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        closeAndFocusTrigger();
        return;
      }
      if (!keyboardNavigation || !menuRef.current) return;

      if (e.key === "Tab") {
        onCloseRef.current();
        return;
      }
      if (e.key !== "ArrowDown" && e.key !== "ArrowUp" && e.key !== "Home" && e.key !== "End") {
        return;
      }
      const items = Array.from(menuRef.current.querySelectorAll<HTMLElement>(MENU_ITEM_SELECTOR));
      if (items.length === 0) return;
      e.preventDefault();
      e.stopPropagation();
      const activeIdx = items.indexOf(document.activeElement as HTMLElement);
      if (e.key === "Home") {
        items[0].focus();
      } else if (e.key === "End") {
        items[items.length - 1].focus();
      } else if (e.key === "ArrowDown") {
        const next = activeIdx < 0 ? 0 : (activeIdx + 1) % items.length;
        items[next].focus();
      } else {
        const prev = activeIdx <= 0 ? items.length - 1 : activeIdx - 1;
        items[prev].focus();
      }
    };

    window.addEventListener("resize", updatePos);
    window.addEventListener("scroll", updatePos, true);
    window.addEventListener("mousedown", onMouseDown, true);
    window.addEventListener("keydown", onKeyDown, true);
    return () => {
      window.cancelAnimationFrame(rafId);
      window.removeEventListener("resize", updatePos);
      window.removeEventListener("scroll", updatePos, true);
      window.removeEventListener("mousedown", onMouseDown, true);
      window.removeEventListener("keydown", onKeyDown, true);
    };
  }, [open, menuWidth, menuHeight, align, keyboardNavigation, closeAndFocusTrigger]);

  return { wrapRef, triggerRef, menuRef, pos, closeAndFocusTrigger };
}

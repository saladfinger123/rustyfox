import { StrictMode } from "react";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { acquireScrollLock, useAnimatedPresence } from "../hooks/useAnimatedPresence";

function Probe({ open }: { open: boolean }) {
  const { mounted, state, onTransitionEnd } = useAnimatedPresence(open, 200);
  if (!mounted) return <div data-testid="probe" data-state="unmounted" />;
  return (
    <div data-testid="probe" data-state={state} onTransitionEnd={onTransitionEnd}>
      dialog
    </div>
  );
}

describe("useAnimatedPresence", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    let frame = 0;
    vi.stubGlobal("requestAnimationFrame", (cb: FrameRequestCallback) => {
      return window.setTimeout(() => cb(++frame * 16), 16);
    });
    vi.stubGlobal("cancelAnimationFrame", (id: number) => {
      window.clearTimeout(id);
    });
  });

  afterEach(() => {
    cleanup();
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it("transitions closed -> entering -> open and exits cleanly on transitionend", () => {
    const { rerender } = render(<Probe open={false} />);
    expect(screen.getByTestId("probe").getAttribute("data-state")).toBe("unmounted");

    rerender(<Probe open />);
    expect(screen.getByTestId("probe").getAttribute("data-state")).toBe("entering");

    act(() => {
      vi.advanceTimersByTime(40);
    });
    expect(screen.getByTestId("probe").getAttribute("data-state")).toBe("open");

    rerender(<Probe open={false} />);
    const el = screen.getByTestId("probe");
    expect(el.getAttribute("data-state")).toBe("exiting");

    const evt = new Event("transitionend", { bubbles: true });
    Object.defineProperty(evt, "propertyName", { value: "opacity" });
    fireEvent(el, evt);
    expect(screen.getByTestId("probe").getAttribute("data-state")).toBe("unmounted");
  });

  it("reverses cleanly when rapidly reopened while exiting", () => {
    const { rerender } = render(<Probe open />);
    act(() => {
      vi.advanceTimersByTime(40);
    });
    expect(screen.getByTestId("probe").getAttribute("data-state")).toBe("open");

    rerender(<Probe open={false} />);
    expect(screen.getByTestId("probe").getAttribute("data-state")).toBe("exiting");

    act(() => {
      vi.advanceTimersByTime(20);
    });
    rerender(<Probe open />);
    act(() => {
      vi.advanceTimersByTime(40);
    });
    expect(screen.getByTestId("probe").getAttribute("data-state")).toBe("open");

    act(() => {
      vi.advanceTimersByTime(300);
    });
    expect(screen.getByTestId("probe").getAttribute("data-state")).toBe("open");
  });

  it("does not leak exit timer in React StrictMode on rapid close -> reopen", () => {
    const { rerender } = render(
      <StrictMode>
        <Probe open />
      </StrictMode>,
    );
    act(() => {
      vi.advanceTimersByTime(40);
    });
    expect(screen.getByTestId("probe").getAttribute("data-state")).toBe("open");

    rerender(
      <StrictMode>
        <Probe open={false} />
      </StrictMode>,
    );
    expect(screen.getByTestId("probe").getAttribute("data-state")).toBe("exiting");

    rerender(
      <StrictMode>
        <Probe open />
      </StrictMode>,
    );
    act(() => {
      vi.advanceTimersByTime(300);
    });
    expect(screen.getByTestId("probe").getAttribute("data-state")).toBe("open");
  });

  it("ref-counts documentElement overflow locks across out-of-order releases", () => {
    document.documentElement.style.overflow = "auto";
    const r1 = acquireScrollLock();
    expect(document.documentElement.style.overflow).toBe("hidden");
    const r2 = acquireScrollLock();
    expect(document.documentElement.style.overflow).toBe("hidden");
    r1();
    expect(document.documentElement.style.overflow).toBe("hidden");
    r2();
    expect(document.documentElement.style.overflow).toBe("auto");
    document.documentElement.style.overflow = "";
  });
});

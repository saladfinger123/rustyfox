import { createRef, useState } from "react";
import { describe, expect, it } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
import { isValidRecipientEntry, RecipientInput, type RecipientInputHandle } from "../components/RecipientInput";

describe("RecipientInput", () => {
  it("validates recipient entries accurately", () => {
    expect(isValidRecipientEntry("alice@example.com")).toBe(true);
    expect(isValidRecipientEntry('"Doe, John" <j.doe@sub.domain.org>')).toBe(true);
    expect(isValidRecipientEntry("not-an-email")).toBe(false);
    expect(isValidRecipientEntry("missing@tld")).toBe(false);
  });

  it("commits typed recipients synchronously on blur and flush without dropping entries", () => {
    const ref = createRef<RecipientInputHandle>();
    let latestValue = "alice@example.com";

    function Harness() {
      const [value, setValue] = useState("alice@example.com");
      return (
        <div>
          <RecipientInput
            ref={ref}
            ariaLabel="收件人"
            value={value}
            onChange={(next) => {
              latestValue = next;
              setValue(next);
            }}
          />
          <button type="button">发送</button>
        </div>
      );
    }

    render(<Harness />);

    const input = screen.getByLabelText("收件人") as HTMLInputElement;
    fireEvent.focus(input);
    fireEvent.change(input, { target: { value: "bob@example.com" } });

    // Synchronous flush (used by Send button & Ctrl+Enter) must include bob@example.com immediately
    const flushed = ref.current!.flush();
    expect(flushed).toBe("alice@example.com, bob@example.com");
    expect(latestValue).toBe("alice@example.com, bob@example.com");

    // Typing another recipient with Chinese comma must split cleanly and commit tail on blur
    fireEvent.change(input, { target: { value: "carol@example.com，dave@example.com" } });
    fireEvent.blur(input, { relatedTarget: screen.getByText("发送") });
    expect(latestValue).toContain("carol@example.com");
    expect(latestValue).toContain("dave@example.com");
  });
});

import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, it, vi } from "vitest";
import { AttachmentPreviewModal } from "../components/AttachmentPreviewModal";

describe("AttachmentPreviewModal", () => {
  afterEach(() => {
    cleanup();
    clearMocks();
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  it("loads binary image via read_attachment_binary, supports zoom clamp, and revokes blob URL on unmount", async () => {
    let urlCounter = 0;
    const createObjectURL = vi.fn(() => `blob:rustyfox/preview-${++urlCounter}`);
    const revokeObjectURL = vi.fn();
    vi.stubGlobal("URL", Object.assign(URL, { createObjectURL, revokeObjectURL }));

    mockIPC((cmd, args) => {
      if (cmd === "read_attachment_preview") {
        expect(args).toEqual({ messageId: "m1", partIndex: 0, binaryTransfer: true });
        return {
          filename: "invoice.png",
          content_type: "image/png",
          size_bytes: 2048,
          kind: "image",
          data_uri: null,
          text_content: null,
          message: null,
        };
      }
      if (cmd === "read_attachment_binary") {
        expect(args).toEqual({ messageId: "m1", partIndex: 0 });
        return new Uint8Array([0x89, 0x50, 0x4e, 0x47]).buffer;
      }
      return null;
    });

    const onClose = vi.fn();
    const { unmount } = render(
      <AttachmentPreviewModal
        open
        messageId="m1"
        partIndex={0}
        filename="invoice.png"
        onClose={onClose}
      />,
    );

    const img = await screen.findByRole("img", { name: "invoice.png" });
    expect(img.getAttribute("src")).toBe("blob:rustyfox/preview-1");
    expect(createObjectURL).toHaveBeenCalledTimes(1);

    const zoomOut = screen.getByTitle("缩小");
    const zoomIn = screen.getByTitle("放大");
    for (let i = 0; i < 6; i += 1) fireEvent.click(zoomOut);
    expect(screen.getByText("25%")).toBeTruthy();
    for (let i = 0; i < 15; i += 1) fireEvent.click(zoomIn);
    expect(screen.getByText("300%")).toBeTruthy();

    fireEvent.keyDown(window, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(1);

    unmount();
    expect(revokeObjectURL).toHaveBeenCalledWith("blob:rustyfox/preview-1");
  });

  it("renders PDF binary preview inside iframe and revokes previous blob URL on attachment switch", async () => {
    let idx = 0;
    const createObjectURL = vi.fn(() => `blob:rustyfox/doc-${++idx}`);
    const revokeObjectURL = vi.fn();
    vi.stubGlobal("URL", Object.assign(URL, { createObjectURL, revokeObjectURL }));

    mockIPC((cmd, args) => {
      if (cmd === "read_attachment_preview") {
        const part = (args as { partIndex: number }).partIndex;
        return {
          filename: part === 0 ? "a.pdf" : "b.pdf",
          content_type: "application/pdf",
          size_bytes: 4096,
          kind: "pdf",
          data_uri: null,
          text_content: null,
          message: null,
        };
      }
      if (cmd === "read_attachment_binary") {
        return new Uint8Array([0x25, 0x50, 0x44, 0x46]).buffer;
      }
      return null;
    });

    const { rerender, unmount } = render(
      <AttachmentPreviewModal
        open
        messageId="m2"
        partIndex={0}
        filename="a.pdf"
        onClose={vi.fn()}
      />,
    );

    const frameA = await screen.findByTitle("PDF 预览 a.pdf");
    expect(frameA.getAttribute("src")).toBe("blob:rustyfox/doc-1");

    rerender(
      <AttachmentPreviewModal
        open
        messageId="m2"
        partIndex={1}
        filename="b.pdf"
        onClose={vi.fn()}
      />,
    );

    await waitFor(() => expect(revokeObjectURL).toHaveBeenCalledWith("blob:rustyfox/doc-1"));
    const frameB = await screen.findByTitle("PDF 预览 b.pdf");
    expect(frameB.getAttribute("src")).toBe("blob:rustyfox/doc-2");

    unmount();
    expect(revokeObjectURL).toHaveBeenCalledWith("blob:rustyfox/doc-2");
  });

  it("revokes late blob URL if unmounted while IPC is still resolving", async () => {
    let idx = 0;
    const createObjectURL = vi.fn(() => `blob:rustyfox/race-${++idx}`);
    const revokeObjectURL = vi.fn();
    vi.stubGlobal("URL", Object.assign(URL, { createObjectURL, revokeObjectURL }));

    let resolveBinary!: (buf: ArrayBuffer) => void;
    mockIPC((cmd) => {
      if (cmd === "read_attachment_preview") {
        return {
          filename: "late.png",
          content_type: "image/png",
          size_bytes: 512,
          kind: "image",
          data_uri: null,
          text_content: null,
          message: null,
        };
      }
      if (cmd === "read_attachment_binary") {
        return new Promise<ArrayBuffer>((resolve) => {
          resolveBinary = resolve;
        });
      }
      return null;
    });

    const { unmount } = render(
      <AttachmentPreviewModal
        open
        messageId="m_race"
        partIndex={0}
        filename="late.png"
        onClose={vi.fn()}
      />,
    );

    await waitFor(() => expect(resolveBinary).toBeTypeOf("function"));
    unmount();
    resolveBinary(new Uint8Array([1, 2, 3]).buffer);

    await waitFor(() => expect(revokeObjectURL).toHaveBeenCalledWith("blob:rustyfox/race-1"));
  });

  it("renders SVG safely as plaintext source without mounting SVG DOM nodes, and handles unsupported fallback", async () => {
    mockIPC((cmd, args) => {
      if (cmd === "read_attachment_preview") {
        const part = (args as { partIndex: number }).partIndex;
        if (part === 0) {
          return {
            filename: "diagram.svg",
            content_type: "image/svg+xml",
            size_bytes: 120,
            kind: "text",
            data_uri: null,
            text_content: '<svg onload="alert(1)"><circle r="10"/></svg>',
            message: "为防止脚本执行，SVG 仅支持纯文本源码预览",
          };
        }
        return {
          filename: "archive.zip",
          content_type: "application/zip",
          size_bytes: 6 * 1024 * 1024,
          kind: "unsupported",
          data_uri: null,
          text_content: null,
          message: "附件超过 5 MB 预览上限，请另存到本地查看",
        };
      }
      return null;
    });

    const { container, rerender } = render(
      <AttachmentPreviewModal
        open
        messageId="m3"
        partIndex={0}
        filename="diagram.svg"
        onClose={vi.fn()}
      />,
    );

    expect(await screen.findByText("为防止脚本执行，SVG 仅支持纯文本源码预览")).toBeTruthy();
    expect(screen.getByText('<svg onload="alert(1)"><circle r="10"/></svg>')).toBeTruthy();
    expect(container.querySelector("svg circle")).toBeNull();

    rerender(
      <AttachmentPreviewModal
        open
        messageId="m3"
        partIndex={1}
        filename="archive.zip"
        onClose={vi.fn()}
      />,
    );

    expect(await screen.findByText("附件超过 5 MB 预览上限，请另存到本地查看")).toBeTruthy();
    expect(screen.getByRole("button", { name: "另存到本地查看" })).toBeTruthy();
  });
});

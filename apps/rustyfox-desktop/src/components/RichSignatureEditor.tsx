import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  AlignCenter,
  AlignLeft,
  AlignRight,
  Bold,
  Code2,
  Eye,
  FileUp,
  Image as ImageIcon,
  Italic,
  Link2,
  Palette,
  RefreshCw,
  Trash2,
  Underline as UnderlineIcon,
} from "lucide-react";
import { toast } from "sonner";
import { api, isTauriRuntime } from "../api";
import { useI18n } from "../i18n";
import {
  MAX_SIGNATURE_HTML_FILE_BYTES,
  MAX_SIGNATURE_IMAGE_BYTES,
  buildImgElementFromPlaceholder,
  buildSignatureIframeSrcDoc,
  countMissingSignatureImages,
  escapeHtmlBasic,
  isSafeSignatureLinkHref,
  renderMissingImgPlaceholdersForDisplay,
  restoreMissingImgPlaceholders,
} from "../utils/signatures";

export interface RichSignatureEditorProps {
  value: string;
  /** Changing `sessionKey` (e.g. switching selected signature) reloads the iframe canvas from `value`. */
  sessionKey: string;
  includeSeparator?: boolean;
  initialMode?: "visual" | "source";
  minHeightPx?: number;
  disabled?: boolean;
  onChangeHtml: (nextHtml: string) => void;
  onImportedHtml?: (res: {
    html_body: string;
    text_body: string;
    missing_image_count: number;
    warnings: string[];
  }) => void;
}

const FONT_FAMILIES: Array<{ label: string; value: string }> = [
  { label: "Arial", value: "Arial, Helvetica, sans-serif" },
  { label: "Microsoft YaHei", value: "'Microsoft YaHei', 'Segoe UI', sans-serif" },
  { label: "Segoe UI", value: "'Segoe UI', Arial, sans-serif" },
  { label: "Calibri", value: "Calibri, Arial, sans-serif" },
  { label: "Georgia", value: "Georgia, serif" },
  { label: "SimSun", value: "SimSun, serif" },
  { label: "Verdana", value: "Verdana, Geneva, sans-serif" },
  { label: "Tahoma", value: "Tahoma, Geneva, sans-serif" },
  { label: "Times New Roman", value: "'Times New Roman', Times, serif" },
  { label: "Consolas", value: "Consolas, monospace" },
];

const FONT_SIZES = ["10px", "11px", "12px", "13px", "14px", "16px", "18px", "20px", "24px"];

const RASTER_MIME_SET = new Set([
  "image/png",
  "image/jpeg",
  "image/jpg",
  "image/gif",
  "image/webp",
  "image/bmp",
]);

function readFileAsDataUrl(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(typeof reader.result === "string" ? reader.result : "");
    reader.onerror = () => reject(reader.error ?? new Error("Failed to read file"));
    reader.readAsDataURL(file);
  });
}

function readFileAsText(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(typeof reader.result === "string" ? reader.result : "");
    reader.onerror = () => reject(reader.error ?? new Error("Failed to read file"));
    reader.readAsText(file);
  });
}

function getCanvasMediaElements(canvas: HTMLElement): HTMLElement[] {
  return Array.from(canvas.querySelectorAll<HTMLElement>('img, [data-rf-missing-wrap="1"]'));
}

function readCleanCanvasHtml(canvas: HTMLElement): string {
  const clone = canvas.cloneNode(true) as HTMLElement;
  clone.querySelectorAll('[data-rf-selected="1"]').forEach((el) => {
    el.removeAttribute("data-rf-selected");
  });
  restoreMissingImgPlaceholders(clone);
  return clone.innerHTML;
}

function isCanvasEffectivelyEmpty(canvas: HTMLElement): boolean {
  if (canvas.querySelector('img, [data-rf-missing-wrap="1"], table, hr')) return false;
  const txt = (canvas.textContent ?? "").replace(/\u00a0/g, " ").trim();
  return txt.length === 0;
}

export function RichSignatureEditor({
  value,
  sessionKey,
  includeSeparator = false,
  initialMode = "visual",
  minHeightPx = 190,
  disabled = false,
  onChangeHtml,
  onImportedHtml,
}: RichSignatureEditorProps) {
  const { t } = useI18n();
  const [mode, setMode] = useState<"visual" | "source">(initialMode);
  const [sourceDraft, setSourceDraft] = useState(value);
  const [sourceDirty, setSourceDirty] = useState(false);
  const [linkOpen, setLinkOpen] = useState(false);
  const [linkUrl, setLinkUrl] = useState("");
  const [textColor, setTextColor] = useState("#171719");
  const [fontFamily, setFontFamily] = useState("");
  const [fontSize, setFontSize] = useState("");
  const [selectedImgInfo, setSelectedImgInfo] = useState<{
    index: number;
    width: string;
    isMissing: boolean;
    alt: string;
  } | null>(null);
  const [frameRevision, setFrameRevision] = useState(0);

  const iframeRef = useRef<HTMLIFrameElement | null>(null);
  const insertImgInputRef = useRef<HTMLInputElement | null>(null);
  const replaceImgInputRef = useRef<HTMLInputElement | null>(null);
  const htmlFileInputRef = useRef<HTMLInputElement | null>(null);
  const replaceTargetIndexRef = useRef<number | null>(null);
  const latestValueRef = useRef(value);
  latestValueRef.current = value;
  const onChangeHtmlRef = useRef(onChangeHtml);
  onChangeHtmlRef.current = onChangeHtml;
  const onImportedHtmlRef = useRef(onImportedHtml);
  onImportedHtmlRef.current = onImportedHtml;

  const sourceAreaId = useId();
  const missingCount = useMemo(() => countMissingSignatureImages(value), [value]);

  // Reload iframe whenever switching signatures (`sessionKey` changes)
  const prevSessionKeyRef = useRef(sessionKey);
  useEffect(() => {
    if (prevSessionKeyRef.current !== sessionKey) {
      prevSessionKeyRef.current = sessionKey;
      setSourceDraft(value);
      setSourceDirty(false);
      setSelectedImgInfo(null);
      setLinkOpen(false);
      setFrameRevision((r) => r + 1);
    }
  }, [sessionKey, value]);

  // Keep sourceDraft synced if value updates while in visual mode
  useEffect(() => {
    if (mode === "visual" && !sourceDirty) {
      setSourceDraft(value);
    }
  }, [mode, value, sourceDirty]);

  const srcDoc = useMemo(
    () =>
      buildSignatureIframeSrcDoc(value, {
        editable: !disabled,
        minHeightPx,
        missingLabel: t("sig.clickToAddImg"),
      }),
    // Only recompute srcDoc when sessionKey, frameRevision, disabled, or mode changes —
    // NOT on every keystroke inside the iframe (which would reset cursor position!).
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [sessionKey, frameRevision, disabled, mode, minHeightPx, t],
  );

  const getCanvas = useCallback((): { doc: Document; canvas: HTMLElement } | null => {
    const iframe = iframeRef.current;
    const doc = iframe?.contentDocument;
    if (!doc) return null;
    const canvas = doc.getElementById("rf-sig-canvas");
    if (!canvas) return null;
    return { doc, canvas };
  }, []);

  const commitCanvasToParent = useCallback(() => {
    const ctx = getCanvas();
    if (!ctx) return;
    const html = readCleanCanvasHtml(ctx.canvas);
    setSourceDraft(html);
    onChangeHtmlRef.current(html);
  }, [getCanvas]);

  const selectImageAtIndex = useCallback(
    (index: number | null) => {
      const ctx = getCanvas();
      if (!ctx) {
        setSelectedImgInfo(null);
        return;
      }
      const items = getCanvasMediaElements(ctx.canvas);
      items.forEach((el, idx) => {
        if (idx === index) el.setAttribute("data-rf-selected", "1");
        else el.removeAttribute("data-rf-selected");
      });
      if (index === null || index < 0 || index >= items.length) {
        setSelectedImgInfo(null);
        return;
      }
      const target = items[index];
      const isMissing =
        target.getAttribute("data-rf-missing-wrap") === "1" ||
        target.getAttribute("data-rf-missing-img") === "1";
      const attrW =
        (target.getAttribute("width") ?? target.getAttribute("data-rf-w") ?? "").replace(
          /[^0-9]/g,
          "",
        );
      const styleW = target.style.width?.replace(/[^0-9]/g, "") ?? "";
      const renderedW =
        target instanceof HTMLImageElement && target.naturalWidth
          ? String(target.naturalWidth)
          : "";
      setSelectedImgInfo({
        index,
        width: attrW || styleW || renderedW,
        isMissing,
        alt: target.getAttribute("alt") ?? target.getAttribute("data-rf-alt") ?? "",
      });
    },
    [getCanvas],
  );

  const validateImageFileToDataUri = useCallback(
    async (file: File): Promise<string | null> => {
      if (file.size > MAX_SIGNATURE_IMAGE_BYTES) {
        toast.error(t("sig.imageTooLarge"));
        return null;
      }
      const mime = file.type.toLowerCase();
      if (mime && (!RASTER_MIME_SET.has(mime) || mime.includes("svg"))) {
        toast.error(t("sig.imageFormatUnsupported"));
        return null;
      }
      const rawDataUri = await readFileAsDataUrl(file);
      if (!rawDataUri.startsWith("data:image/") || rawDataUri.toLowerCase().includes("image/svg")) {
        toast.error(t("sig.imageFormatUnsupported"));
        return null;
      }
      try {
        return await api.validateSignatureImage(rawDataUri);
      } catch (err) {
        toast.error(String(err));
        return null;
      }
    },
    [t],
  );

  const handleInsertImageFile = useCallback(
    async (file: File) => {
      if (disabled) return;
      const validDataUri = await validateImageFileToDataUri(file);
      if (!validDataUri) return;
      const alt = escapeHtmlBasic(file.name.replace(/\.[^.]+$/, "") || "signature-logo");
      const imgTag = `<img src="${validDataUri}" alt="${alt}" style="display: inline-block; max-width: 100%; height: auto; border: 0;" />`;
      if (mode === "source") {
        const next = `${sourceDraft}${imgTag}`;
        setSourceDraft(next);
        setSourceDirty(true);
        onChangeHtmlRef.current(next);
        return;
      }
      const ctx = getCanvas();
      if (!ctx) return;
      ctx.canvas.focus();
      const inserted = ctx.doc.execCommand("insertHTML", false, imgTag);
      if (!inserted) {
        const img = ctx.doc.createElement("img");
        img.setAttribute("src", validDataUri);
        img.setAttribute("alt", file.name.replace(/\.[^.]+$/, "") || "signature-logo");
        img.setAttribute("style", "display: inline-block; max-width: 100%; height: auto; border: 0;");
        ctx.canvas.appendChild(img);
      }
      commitCanvasToParent();
    },
    [disabled, validateImageFileToDataUri, mode, sourceDraft, getCanvas, commitCanvasToParent],
  );

  const handleReplaceImageFile = useCallback(
    async (file: File) => {
      if (disabled) return;
      const targetIdx = replaceTargetIndexRef.current;
      replaceTargetIndexRef.current = null;
      const validDataUri = await validateImageFileToDataUri(file);
      if (!validDataUri) return;

      if (mode === "visual") {
        const ctx = getCanvas();
        if (ctx) {
          const items = getCanvasMediaElements(ctx.canvas);
          const target =
            targetIdx !== null && targetIdx >= 0 && targetIdx < items.length
              ? items[targetIdx]
              : items.find(
                  (el) =>
                    el.getAttribute("data-rf-missing-wrap") === "1" ||
                    el.getAttribute("data-rf-missing-img") === "1",
                );
          if (target) {
            const idx = items.indexOf(target);
            if (target.getAttribute("data-rf-missing-wrap") === "1") {
              // Rebuild original <img> preserving width, height, style, alt, border, align verbatim
              const newImg = buildImgElementFromPlaceholder(ctx.doc, target, validDataUri);
              target.replaceWith(newImg);
            } else {
              target.setAttribute("src", validDataUri);
              target.removeAttribute("data-rf-missing-img");
              target.removeAttribute("data-rf-missing-reason");
            }
            commitCanvasToParent();
            selectImageAtIndex(idx >= 0 ? idx : null);
            toast.success(t("sig.imageReplaced"));
            return;
          }
        }
      }

      // Fallback (e.g. source mode or DOMParser replacement)
      if (typeof DOMParser !== "undefined") {
        const doc = new DOMParser().parseFromString(latestValueRef.current, "text/html");
        const imgs = Array.from(doc.body.querySelectorAll("img"));
        const target =
          targetIdx !== null && targetIdx >= 0 && targetIdx < imgs.length
            ? imgs[targetIdx]
            : imgs.find((im) => im.getAttribute("data-rf-missing-img") === "1");
        if (target) {
          target.setAttribute("src", validDataUri);
          target.removeAttribute("data-rf-missing-img");
          target.removeAttribute("data-rf-missing-reason");
          const next = doc.body.innerHTML;
          setSourceDraft(next);
          onChangeHtmlRef.current(next);
          setFrameRevision((r) => r + 1);
          toast.success(t("sig.imageReplaced"));
        }
      }
    },
    [disabled, validateImageFileToDataUri, mode, getCanvas, commitCanvasToParent, selectImageAtIndex, t],
  );

  const triggerReplaceMissingImage = useCallback((imgIndex: number | null) => {
    if (disabled) return;
    replaceTargetIndexRef.current = imgIndex;
    replaceImgInputRef.current?.click();
  }, [disabled]);

  const handleImportHtmlClick = useCallback(async () => {
    if (disabled) return;
    if (isTauriRuntime()) {
      try {
        const picked = await api.pickPath("html-file");
        if (!picked) return;
        const imported = await api.importSignatureHtmlFile(picked);
        setSourceDraft(imported.html_body);
        setSourceDirty(false);
        onChangeHtmlRef.current(imported.html_body);
        onImportedHtmlRef.current?.(imported);
        setFrameRevision((r) => r + 1);
        if (imported.missing_image_count > 0) {
          toast.info(t("sig.importedWithMissing", { count: imported.missing_image_count }));
        } else {
          toast.success(t("sig.importedSuccess"));
        }
      } catch (err) {
        toast.error(t("sig.importFailed", { err: String(err) }));
      }
    } else {
      htmlFileInputRef.current?.click();
    }
  }, [disabled, t]);

  const handleImportHtmlFileFallback = useCallback(
    async (file: File) => {
      if (file.size > MAX_SIGNATURE_HTML_FILE_BYTES) {
        toast.error(t("sig.htmlFileTooLarge"));
        return;
      }
      try {
        const raw = await readFileAsText(file);
        const imported = await api.sanitizeSignatureHtml(raw);
        setSourceDraft(imported.html_body);
        setSourceDirty(false);
        onChangeHtmlRef.current(imported.html_body);
        onImportedHtmlRef.current?.(imported);
        setFrameRevision((r) => r + 1);
        if (imported.missing_image_count > 0) {
          toast.info(t("sig.importedWithMissing", { count: imported.missing_image_count }));
        } else {
          toast.success(t("sig.importedSuccess"));
        }
      } catch (err) {
        toast.error(t("sig.importFailed", { err: String(err) }));
      }
    },
    [t],
  );

  // Wire up iframe DOM listeners on load
  const attachIframeListeners = useCallback(() => {
    const ctx = getCanvas();
    if (!ctx) return () => {};
    const { doc, canvas } = ctx;

    const handleInput = () => {
      commitCanvasToParent();
    };

    const handleClick = (e: MouseEvent) => {
      const rawTarget = e.target as HTMLElement | null;
      const missingWrap = rawTarget?.closest<HTMLElement>('[data-rf-missing-wrap="1"]') ?? null;
      const imgEl = rawTarget?.tagName.toLowerCase() === "img" ? rawTarget : null;
      const mediaEl = missingWrap ?? imgEl;
      if (mediaEl) {
        const items = getCanvasMediaElements(canvas);
        const idx = items.indexOf(mediaEl);
        selectImageAtIndex(idx >= 0 ? idx : null);
        if (missingWrap || mediaEl.getAttribute("data-rf-missing-img") === "1") {
          e.preventDefault();
          triggerReplaceMissingImage(idx >= 0 ? idx : null);
        }
      } else {
        selectImageAtIndex(null);
      }
    };

    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key !== "Enter" && e.key !== " ") return;
      const rawTarget = e.target as HTMLElement | null;
      const missingWrap = rawTarget?.closest<HTMLElement>('[data-rf-missing-wrap="1"]') ?? null;
      if (!missingWrap) return;
      e.preventDefault();
      const items = getCanvasMediaElements(canvas);
      const idx = items.indexOf(missingWrap);
      selectImageAtIndex(idx >= 0 ? idx : null);
      triggerReplaceMissingImage(idx >= 0 ? idx : null);
    };

    const handlePaste = (e: ClipboardEvent) => {
      if (disabled) {
        e.preventDefault();
        return;
      }
      const cd = e.clipboardData;
      if (!cd) return;
      const htmlData = cd.getData("text/html");
      const textData = cd.getData("text/plain");
      const imgFiles: File[] = [];
      for (const item of Array.from(cd.items ?? [])) {
        if (item.kind === "file" && item.type.toLowerCase().startsWith("image/")) {
          const f = item.getAsFile();
          if (f) imgFiles.push(f);
        }
      }

      if (htmlData && htmlData.trim()) {
        e.preventDefault();
        void (async () => {
          try {
            let res = await api.sanitizeSignatureHtml(htmlData);
            // Word/Outlook often puts HTML with a `file://` image + the raster bitmap on the clipboard
            if (imgFiles.length === 1 && res.missing_image_count === 1 && typeof DOMParser !== "undefined") {
              const validUri = await validateImageFileToDataUri(imgFiles[0]);
              if (validUri) {
                const parsed = new DOMParser().parseFromString(res.html_body, "text/html");
                const placeholder = parsed.body.querySelector('img[data-rf-missing-img="1"]');
                if (placeholder) {
                  placeholder.setAttribute("src", validUri);
                  placeholder.removeAttribute("data-rf-missing-img");
                  placeholder.removeAttribute("data-rf-missing-reason");
                  res = {
                    ...res,
                    html_body: parsed.body.innerHTML,
                    missing_image_count: countMissingSignatureImages(parsed.body.innerHTML),
                  };
                }
              }
            }
            const cur = getCanvas();
            if (!cur) return;
            const displayHtml = renderMissingImgPlaceholdersForDisplay(
              res.html_body,
              t("sig.clickToAddImg"),
            );
            if (isCanvasEffectivelyEmpty(cur.canvas)) {
              cur.canvas.innerHTML = displayHtml;
            } else {
              cur.canvas.focus();
              const ok = cur.doc.execCommand("insertHTML", false, displayHtml);
              if (!ok) {
                cur.canvas.insertAdjacentHTML("beforeend", displayHtml);
              }
            }
            commitCanvasToParent();
            onImportedHtmlRef.current?.(res);
            if (res.missing_image_count > 0) {
              toast.info(t("sig.importedWithMissing", { count: res.missing_image_count }));
            }
          } catch (err) {
            toast.error(t("sig.pasteFailed", { err: String(err) }));
          }
        })();
        return;
      }

      if (imgFiles.length > 0) {
        e.preventDefault();
        for (const f of imgFiles) {
          void handleInsertImageFile(f);
        }
        return;
      }

      if (textData) {
        e.preventDefault();
        const escaped = escapeHtmlBasic(textData).replace(/\r\n/g, "\n").replace(/\n/g, "<br/>");
        canvas.focus();
        const ok = doc.execCommand("insertHTML", false, escaped);
        if (!ok) {
          canvas.insertAdjacentHTML("beforeend", escaped);
        }
        commitCanvasToParent();
      }
    };

    canvas.addEventListener("input", handleInput);
    canvas.addEventListener("click", handleClick);
    canvas.addEventListener("keydown", handleKeyDown);
    canvas.addEventListener("paste", handlePaste);
    return () => {
      canvas.removeEventListener("input", handleInput);
      canvas.removeEventListener("click", handleClick);
      canvas.removeEventListener("keydown", handleKeyDown);
      canvas.removeEventListener("paste", handlePaste);
    };
  }, [
    getCanvas,
    commitCanvasToParent,
    selectImageAtIndex,
    triggerReplaceMissingImage,
    disabled,
    validateImageFileToDataUri,
    handleInsertImageFile,
    t,
  ]);

  const cleanupRef = useRef<(() => void) | null>(null);
  useEffect(() => {
    return () => {
      cleanupRef.current?.();
      cleanupRef.current = null;
    };
  }, []);

  const execVisualCmd = (cmd: string, val?: string) => {
    if (disabled || mode !== "visual") return;
    const ctx = getCanvas();
    if (!ctx) return;
    ctx.canvas.focus();
    ctx.doc.execCommand("styleWithCSS", false, "true");
    ctx.doc.execCommand(cmd, false, val);
    commitCanvasToParent();
  };

  const applyFontSizePx = (px: string) => {
    setFontSize(px);
    if (!px || disabled || mode !== "visual") return;
    const ctx = getCanvas();
    if (!ctx) return;
    ctx.canvas.focus();
    const sel = ctx.doc.getSelection();
    if (!sel || sel.rangeCount === 0) return;
    const range = sel.getRangeAt(0);
    if (range.collapsed) {
      const span = ctx.doc.createElement("span");
      span.style.fontSize = px;
      span.innerHTML = "&#8203;";
      range.insertNode(span);
      range.setStart(span.firstChild ?? span, 1);
      range.collapse(true);
      sel.removeAllRanges();
      sel.addRange(range);
    } else {
      const span = ctx.doc.createElement("span");
      span.style.fontSize = px;
      try {
        range.surroundContents(span);
      } catch {
        const frag = range.extractContents();
        span.appendChild(frag);
        range.insertNode(span);
      }
    }
    commitCanvasToParent();
  };

  const applyLink = () => {
    const href = linkUrl.trim();
    if (!href) {
      execVisualCmd("unlink");
      setLinkOpen(false);
      return;
    }
    if (!isSafeSignatureLinkHref(href)) {
      toast.error(t("sig.invalidLinkUrl"));
      return;
    }
    execVisualCmd("createLink", href);
    setLinkOpen(false);
  };

  const applySelectedImgWidth = (rawWidth: string) => {
    if (!selectedImgInfo || disabled) return;
    setSelectedImgInfo((prev) => (prev ? { ...prev, width: rawWidth } : null));
    const ctx = getCanvas();
    if (!ctx) return;
    const items = getCanvasMediaElements(ctx.canvas);
    const target = items[selectedImgInfo.index];
    if (!target) return;
    const num = Number.parseInt(rawWidth, 10);
    if (target.getAttribute("data-rf-missing-wrap") === "1") {
      if (Number.isFinite(num) && num >= 8 && num <= 1200) {
        target.style.width = `${num}px`;
        target.setAttribute("data-rf-w", String(num));
      } else if (!rawWidth.trim()) {
        target.style.width = "";
        target.removeAttribute("data-rf-w");
      }
      commitCanvasToParent();
      return;
    }
    if (!rawWidth.trim()) {
      target.removeAttribute("width");
      target.style.width = "";
      target.style.height = "auto";
    } else if (Number.isFinite(num) && num >= 8 && num <= 1200) {
      target.setAttribute("width", String(num));
      target.style.width = `${num}px`;
      target.style.height = "auto";
    }
    commitCanvasToParent();
  };

  const removeSelectedImg = () => {
    if (!selectedImgInfo || disabled) return;
    const ctx = getCanvas();
    if (!ctx) return;
    const items = getCanvasMediaElements(ctx.canvas);
    const target = items[selectedImgInfo.index];
    if (target) {
      target.remove();
      setSelectedImgInfo(null);
      commitCanvasToParent();
    }
  };

  const switchMode = async (nextMode: "visual" | "source") => {
    if (nextMode === mode) return;
    if (nextMode === "source") {
      setSourceDraft(latestValueRef.current);
      setSourceDirty(false);
      setSelectedImgInfo(null);
      setMode("source");
    } else {
      if (sourceDirty) {
        try {
          const res = await api.sanitizeSignatureHtml(sourceDraft);
          setSourceDraft(res.html_body);
          onChangeHtmlRef.current(res.html_body);
          onImportedHtmlRef.current?.(res);
          setSourceDirty(false);
        } catch (err) {
          toast.error(String(err));
          return;
        }
      }
      setMode("visual");
      setFrameRevision((r) => r + 1);
    }
  };

  return (
    <div className="rf-sig-editor-box" data-sig-mode={mode}>
      <input
        ref={insertImgInputRef}
        type="file"
        accept="image/png,image/jpeg,image/gif,image/webp,image/bmp"
        style={{ display: "none" }}
        onChange={(e) => {
          const f = e.target.files?.[0];
          if (f) void handleInsertImageFile(f);
          e.target.value = "";
        }}
      />
      <input
        ref={replaceImgInputRef}
        type="file"
        accept="image/png,image/jpeg,image/gif,image/webp,image/bmp"
        style={{ display: "none" }}
        onChange={(e) => {
          const f = e.target.files?.[0];
          if (f) void handleReplaceImageFile(f);
          e.target.value = "";
        }}
      />
      <input
        ref={htmlFileInputRef}
        type="file"
        accept=".html,.htm,text/html"
        style={{ display: "none" }}
        onChange={(e) => {
          const f = e.target.files?.[0];
          if (f) void handleImportHtmlFileFallback(f);
          e.target.value = "";
        }}
      />

      {/* Top toolbar: formatting controls + import HTML + Visual / Source segmented switch */}
      <div className="rf-editor-toolbar rf-sig-toolbar">
        <div className="rf-sig-toolbar-group" role="toolbar" aria-label={t("sig.toolbarAria")}>
          <button
            type="button"
            className="rf-icon-btn"
            disabled={disabled || mode !== "visual"}
            onClick={() => execVisualCmd("bold")}
            title={t("compose.fmtBold")}
            aria-label={t("compose.fmtBold")}
          >
            <Bold size={13} />
          </button>
          <button
            type="button"
            className="rf-icon-btn"
            disabled={disabled || mode !== "visual"}
            onClick={() => execVisualCmd("italic")}
            title={t("compose.fmtItalic")}
            aria-label={t("compose.fmtItalic")}
          >
            <Italic size={13} />
          </button>
          <button
            type="button"
            className="rf-icon-btn"
            disabled={disabled || mode !== "visual"}
            onClick={() => execVisualCmd("underline")}
            title={t("sig.fmtUnderline")}
            aria-label={t("sig.fmtUnderline")}
          >
            <UnderlineIcon size={13} />
          </button>

          <label
            className="rf-icon-btn rf-sig-color-btn"
            title={t("sig.fmtColor")}
            aria-label={t("sig.fmtColor")}
          >
            <Palette size={13} />
            <span className="rf-sig-color-swatch" style={{ backgroundColor: textColor }} />
            <input
              type="color"
              className="rf-sr-only"
              disabled={disabled || mode !== "visual"}
              value={textColor}
              aria-label={t("sig.fmtColor")}
              onChange={(e) => {
                setTextColor(e.target.value);
                execVisualCmd("foreColor", e.target.value);
              }}
            />
          </label>

          <select
            className="rf-input rf-sig-toolbar-select"
            aria-label={t("sig.fmtFontFamily")}
            title={t("sig.fmtFontFamily")}
            disabled={disabled || mode !== "visual"}
            value={fontFamily}
            onChange={(e) => {
              setFontFamily(e.target.value);
              if (e.target.value) execVisualCmd("fontName", e.target.value);
            }}
          >
            <option value="">{t("sig.fontFamilyPlaceholder")}</option>
            {FONT_FAMILIES.map((f) => (
              <option key={f.label} value={f.value}>
                {f.label}
              </option>
            ))}
          </select>

          <select
            className="rf-input rf-sig-toolbar-select rf-sig-size-select"
            aria-label={t("sig.fmtFontSize")}
            title={t("sig.fmtFontSize")}
            disabled={disabled || mode !== "visual"}
            value={fontSize}
            onChange={(e) => applyFontSizePx(e.target.value)}
          >
            <option value="">{t("sig.fontSizePlaceholder")}</option>
            {FONT_SIZES.map((sz) => (
              <option key={sz} value={sz}>
                {sz}
              </option>
            ))}
          </select>

          <button
            type="button"
            className="rf-icon-btn"
            disabled={disabled || mode !== "visual"}
            onClick={() => execVisualCmd("justifyLeft")}
            title={t("sig.alignLeft")}
            aria-label={t("sig.alignLeft")}
          >
            <AlignLeft size={13} />
          </button>
          <button
            type="button"
            className="rf-icon-btn"
            disabled={disabled || mode !== "visual"}
            onClick={() => execVisualCmd("justifyCenter")}
            title={t("sig.alignCenter")}
            aria-label={t("sig.alignCenter")}
          >
            <AlignCenter size={13} />
          </button>
          <button
            type="button"
            className="rf-icon-btn"
            disabled={disabled || mode !== "visual"}
            onClick={() => execVisualCmd("justifyRight")}
            title={t("sig.alignRight")}
            aria-label={t("sig.alignRight")}
          >
            <AlignRight size={13} />
          </button>

          <button
            type="button"
            className={`rf-icon-btn${linkOpen ? " active" : ""}`}
            disabled={disabled || mode !== "visual"}
            onClick={() => setLinkOpen((v) => !v)}
            title={t("compose.fmtLink")}
            aria-label={t("compose.fmtLink")}
          >
            <Link2 size={13} />
          </button>

          <button
            type="button"
            className="rf-icon-btn"
            disabled={disabled}
            onClick={() => insertImgInputRef.current?.click()}
            title={t("sig.fmtImage")}
            aria-label={t("sig.fmtImage")}
          >
            <ImageIcon size={13} />
          </button>

          <button
            type="button"
            className="rf-btn-secondary rf-sig-import-btn"
            disabled={disabled}
            onClick={() => void handleImportHtmlClick()}
            title={t("sig.importHtmlTip")}
          >
            <FileUp size={12} />
            <span>{t("sig.importHtmlBtn")}</span>
          </button>
        </div>

        {/* Visual / HTML Source segmented switch */}
        <div className="rf-sig-mode-tabs" role="tablist" aria-label={t("sig.editorModeAria")}>
          <button
            type="button"
            role="tab"
            aria-selected={mode === "visual"}
            className={`rf-sig-mode-tab${mode === "visual" ? " active" : ""}`}
            onClick={() => void switchMode("visual")}
          >
            <Eye size={12} />
            <span>{t("sig.modeVisual")}</span>
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={mode === "source"}
            className={`rf-sig-mode-tab${mode === "source" ? " active" : ""}`}
            onClick={() => void switchMode("source")}
          >
            <Code2 size={12} />
            <span>{t("sig.modeSource")}</span>
          </button>
        </div>
      </div>

      {/* Inline link popover */}
      {linkOpen && mode === "visual" && !disabled && (
        <div className="rf-sig-subbar">
          <input
            className="rf-input"
            style={{ height: 24, width: 230, fontSize: 12 }}
            value={linkUrl}
            onChange={(e) => setLinkUrl(e.target.value)}
            placeholder={t("compose.fmtLinkPlaceholder")}
            aria-label={t("compose.fmtLink")}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                applyLink();
              } else if (e.key === "Escape") {
                setLinkOpen(false);
              }
            }}
          />
          <button
            type="button"
            className="rf-btn-secondary"
            style={{ height: 24, fontSize: 11.5 }}
            onClick={applyLink}
          >
            {t("compose.fmtLinkApply")}
          </button>
        </div>
      )}

      {/* Contextual image resize / replace bar when an image is clicked */}
      {selectedImgInfo && mode === "visual" && !disabled && (
        <div className="rf-sig-subbar" role="region" aria-label={t("sig.imgControlsAria")}>
          <span style={{ fontSize: 11.5, color: "var(--ink-secondary)", fontWeight: 500 }}>
            {selectedImgInfo.alt || t("sig.selectedImageLabel")}
          </span>
          <label style={{ display: "inline-flex", alignItems: "center", gap: 4, fontSize: 11.5 }}>
            <span>{t("sig.imgWidthLabel")}</span>
            <input
              type="number"
              min={16}
              max={1200}
              className="rf-input"
              style={{ width: 68, height: 22, fontSize: 11.5, padding: "0 6px" }}
              value={selectedImgInfo.width}
              onChange={(e) => applySelectedImgWidth(e.target.value)}
              aria-label={t("sig.imgWidthLabel")}
            />
            <span style={{ color: "var(--ink-tertiary)" }}>px</span>
          </label>
          <button
            type="button"
            className="rf-btn-secondary"
            style={{ height: 22, fontSize: 11 }}
            onClick={() => triggerReplaceMissingImage(selectedImgInfo.index)}
          >
            <RefreshCw size={11} />
            <span>{t("sig.replaceImgBtn")}</span>
          </button>
          <button
            type="button"
            className="rf-icon-btn"
            style={{ width: 22, height: 22 }}
            title={t("sig.removeImgBtn")}
            aria-label={t("sig.removeImgBtn")}
            onClick={removeSelectedImg}
          >
            <Trash2 size={11} />
          </button>
        </div>
      )}

      {/* Missing-image notice banner */}
      {missingCount > 0 && (
        <div className="rf-sig-missing-banner" role="alert">
          <div style={{ display: "inline-flex", alignItems: "center", gap: 6, minWidth: 0 }}>
            <AlertTriangle size={14} style={{ flexShrink: 0 }} />
            <span>{t("sig.missingImagesBanner", { count: missingCount })}</span>
          </div>
          {!disabled && (
            <button
              type="button"
              className="rf-btn-secondary"
              style={{ height: 24, fontSize: 11.5, flexShrink: 0 }}
              onClick={() => triggerReplaceMissingImage(null)}
            >
              <ImageIcon size={12} />
              <span>{t("sig.replaceNextMissingBtn")}</span>
            </button>
          )}
        </div>
      )}

      {/* Visual isolated iframe OR HTML Source textarea */}
      {mode === "visual" ? (
        <div className="rf-sig-paper-wrap">
          {includeSeparator && (
            <div className="rf-sig-sep-preview" aria-hidden="true">
              <hr className="rf-sig-sep-preview-line" />
            </div>
          )}
          <iframe
            key={`${sessionKey}_${frameRevision}`}
            ref={iframeRef}
            className="rf-sig-visual-frame"
            style={{ minHeight: minHeightPx }}
            title={t("sig.visualEditorTitle")}
            sandbox="allow-same-origin"
            srcDoc={srcDoc}
            onLoad={() => {
              cleanupRef.current?.();
              cleanupRef.current = attachIframeListeners();
            }}
          />
        </div>
      ) : (
        <div className="rf-sig-source-wrap">
          <textarea
            id={sourceAreaId}
            className="rf-sig-source-textarea mono"
            style={{ minHeight: minHeightPx }}
            aria-label={t("sig.sourceEditorAria")}
            disabled={disabled}
            spellCheck={false}
            value={sourceDraft}
            onChange={(e) => {
              setSourceDraft(e.target.value);
              setSourceDirty(true);
              onChangeHtmlRef.current(e.target.value);
            }}
            placeholder={t("sig.sourcePlaceholder")}
          />
        </div>
      )}
    </div>
  );
}

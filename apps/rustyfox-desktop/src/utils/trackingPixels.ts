/**
 * Tracking pixel detection and HTML remote-image analysis.
 *
 * Rules:
 * 1. Both width and height <= 2px (HTML attributes or inline styles, including 0 / 1px / 2px).
 *    Single-axis small elements (e.g. horizontal 600x1 dividers or vertical 1x24 separators)
 *    and ordinary icons (e.g. 16x16) are NOT classified as tracking pixels.
 * 2. Visually hidden images (`display:none`, `visibility:hidden|collapse`, `opacity:0`, `hidden`
 *    attribute, or hidden/zero-size clipped wrapper ancestors).
 * 3. Curated host + path patterns for well-known email open-tracking beacons (never whole-domain,
 *    so ordinary CDN/content images on the same vendor domain are preserved).
 * 4. Same-URL dual-use: if a URL appears anywhere in the HTML as a normal image, it is treated
 *    as a normal image rather than a blocked tracker.
 */

interface OpenTrackerRule {
  hostSuffix: string;
  pathMatch: (lowerPath: string) => boolean;
}

const KNOWN_OPEN_TRACKER_RULES: readonly OpenTrackerRule[] = [
  // Google Analytics measurement beacons
  {
    hostSuffix: "google-analytics.com",
    pathMatch: (p) =>
      p === "/collect" ||
      p.startsWith("/collect/") ||
      p === "/r/collect" ||
      p === "/g/collect" ||
      p === "/__utm.gif",
  },
  // Mailchimp & Mandrill open tracking
  {
    hostSuffix: "list-manage.com",
    pathMatch: (p) => p.startsWith("/track/open.php"),
  },
  {
    hostSuffix: "mandrillapp.com",
    pathMatch: (p) => p.startsWith("/track/open.php"),
  },
  // SendGrid open tracking
  {
    hostSuffix: "sendgrid.net",
    pathMatch: (p) => p.startsWith("/wf/open"),
  },
  // Mailgun open tracking
  {
    hostSuffix: "mailgun.org",
    pathMatch: (p) => p.startsWith("/o/"),
  },
  {
    hostSuffix: "mailgun.net",
    pathMatch: (p) => p.startsWith("/o/"),
  },
  // Amazon SES open tracking
  {
    hostSuffix: "awstrack.me",
    pathMatch: (p) => p.startsWith("/i0/"),
  },
  // Postmark open tracking
  {
    hostSuffix: "pstmrk.it",
    pathMatch: (p) => p.startsWith("/open") || p.startsWith("/o/"),
  },
  {
    hostSuffix: "postmarkapp.com",
    pathMatch: (p) => p.startsWith("/open") || p.startsWith("/o/"),
  },
  // HubSpot open tracking
  {
    hostSuffix: "hubspotemail.net",
    pathMatch: (p) => p.startsWith("/e2t/o/") || p.startsWith("/e3t/o/") || p.startsWith("/e2t/to/"),
  },
  {
    hostSuffix: "hs-analytics.net",
    pathMatch: (p) => p.startsWith("/__ptq.gif"),
  },
  // Constant Contact open tracking
  {
    hostSuffix: "rs6.net",
    pathMatch: (p) => p.startsWith("/on.jsp"),
  },
  // Brevo / Sendinblue open tracking
  {
    hostSuffix: "mailinblue.com",
    pathMatch: (p) => p.startsWith("/tr/op/"),
  },
  {
    hostSuffix: "sibmail.com",
    pathMatch: (p) => p.startsWith("/tr/op/"),
  },
  // Klaviyo open tracking
  {
    hostSuffix: "klclick.com",
    pathMatch: (p) => p.startsWith("/o/"),
  },
  {
    hostSuffix: "klclick1.com",
    pathMatch: (p) => p.startsWith("/o/"),
  },
  {
    hostSuffix: "klclick2.com",
    pathMatch: (p) => p.startsWith("/o/"),
  },
  // Customer.io open tracking
  {
    hostSuffix: "customeriomail.com",
    pathMatch: (p) => p.startsWith("/e/o/"),
  },
  // MailerLite open tracking
  {
    hostSuffix: "mlsend.com",
    pathMatch: (p) => p.startsWith("/te/o/"),
  },
  // Mailtrack / Mixmax / Yesware / Streak personal open beacons
  {
    hostSuffix: "mailtrack.io",
    pathMatch: (p) => p.startsWith("/trace/mail/"),
  },
  {
    hostSuffix: "mixmax.com",
    pathMatch: (p) => p.startsWith("/api/track/"),
  },
  {
    hostSuffix: "yesware.com",
    pathMatch: (p) => p.startsWith("/t/"),
  },
  {
    hostSuffix: "mailfoogae.appspot.com",
    pathMatch: (p) => p === "/t" || p.startsWith("/t/"),
  },
  // Campaign Monitor open pixels
  {
    hostSuffix: "createsend1.com",
    pathMatch: (p) => p.startsWith("/t/") && p.endsWith("/o.gif"),
  },
  {
    hostSuffix: "cmail19.com",
    pathMatch: (p) => p.startsWith("/t/") && p.endsWith("/o.gif"),
  },
  {
    hostSuffix: "cmail20.com",
    pathMatch: (p) => p.startsWith("/t/") && p.endsWith("/o.gif"),
  },
];

function hostMatchesSuffix(host: string, suffix: string): boolean {
  return host === suffix || host.endsWith(`.${suffix}`);
}

export function isKnownTrackingPixelUrl(rawUrl: string): boolean {
  const trimmed = rawUrl.trim();
  if (!/^https?:\/\//i.test(trimmed)) return false;
  let parsed: URL;
  try {
    parsed = new URL(trimmed);
  } catch {
    return false;
  }
  const host = parsed.hostname.toLowerCase();
  const path = parsed.pathname.toLowerCase();
  for (const rule of KNOWN_OPEN_TRACKER_RULES) {
    if (hostMatchesSuffix(host, rule.hostSuffix) && rule.pathMatch(path)) {
      return true;
    }
  }
  return false;
}

function parseInlineStyleMap(styleAttr: string | null): Map<string, string> {
  const map = new Map<string, string>();
  if (!styleAttr) return map;
  for (const decl of styleAttr.split(";")) {
    const colonIdx = decl.indexOf(":");
    if (colonIdx <= 0) continue;
    const prop = decl.slice(0, colonIdx).trim().toLowerCase();
    const val = decl
      .slice(colonIdx + 1)
      .replace(/\s*!important\s*$/i, "")
      .trim()
      .toLowerCase();
    if (prop && val) {
      map.set(prop, val);
    }
  }
  return map;
}

/**
 * Parse a CSS/HTML dimension string into pixels when it represents a concrete small length.
 * Returns `null` for percentages, `auto`, or non-fixed units like `em`/`rem`.
 */
export function parsePixelDimension(raw: string | null | undefined): number | null {
  if (!raw) return null;
  const cleaned = raw
    .trim()
    .toLowerCase()
    .replace(/\s*!important\s*$/i, "")
    .trim();
  if (!cleaned || cleaned === "auto" || cleaned === "none" || cleaned.endsWith("%")) {
    return null;
  }
  const match = cleaned.match(/^([+-]?(?:\d+\.?\d*|\.\d+))(px|pt)?$/);
  if (!match) return null;
  const val = Number(match[1]);
  if (!Number.isFinite(val) || val < 0) return null;
  const unit = match[2] ?? "px";
  return unit === "pt" ? val * (4 / 3) : val;
}

function resolveEffectiveDimensionPx(
  el: Element,
  styleMap: Map<string, string>,
  axis: "width" | "height",
): number | null {
  const styleVal = styleMap.get(axis);
  if (styleVal !== undefined) {
    return parsePixelDimension(styleVal);
  }
  const maxVal = styleMap.get(`max-${axis}`);
  const parsedMax = parsePixelDimension(maxVal);
  if (parsedMax !== null && parsedMax <= 2) {
    return parsedMax;
  }
  return parsePixelDimension(el.getAttribute(axis));
}

/**
 * Returns `true` ONLY when BOTH width AND height are explicitly `<= 2px` (including `0`).
 * Single-axis thin dividers (e.g. `width="600" height="1"`) and normal small icons (`16x16`)
 * return `false`.
 */
export function isTinyTrackingImage(el: Element): boolean {
  const styleMap = parseInlineStyleMap(el.getAttribute("style"));
  const w = resolveEffectiveDimensionPx(el, styleMap, "width");
  const h = resolveEffectiveDimensionPx(el, styleMap, "height");
  return w !== null && h !== null && w >= 0 && w <= 2 && h >= 0 && h <= 2;
}

function isElementItselfHidden(el: Element, isAncestorWrapper: boolean): boolean {
  if (el.hasAttribute("hidden")) return true;
  const styleMap = parseInlineStyleMap(el.getAttribute("style"));
  const display = styleMap.get("display");
  if (display === "none") return true;
  const visibility = styleMap.get("visibility");
  if (visibility === "hidden" || visibility === "collapse") return true;
  const opacityRaw = styleMap.get("opacity");
  if (opacityRaw !== undefined) {
    const op = Number(opacityRaw);
    if (Number.isFinite(op) && op <= 0.01) return true;
  }
  if (isAncestorWrapper) {
    const overflow = styleMap.get("overflow") ?? styleMap.get("overflow-y");
    if (overflow === "hidden" || overflow === "clip") {
      const maxH = parsePixelDimension(styleMap.get("max-height"));
      if (maxH !== null && maxH === 0) return true;
      const w = parsePixelDimension(styleMap.get("width"));
      const h = parsePixelDimension(styleMap.get("height"));
      if (w !== null && h !== null && w <= 2 && h <= 2) return true;
    }
  }
  return false;
}

export function isVisuallyHiddenElement(el: Element): boolean {
  let cur: Element | null = el;
  let depth = 0;
  while (cur && cur.tagName !== "BODY" && cur.tagName !== "HTML") {
    if (isElementItselfHidden(cur, depth > 0)) {
      return true;
    }
    cur = cur.parentElement;
    depth += 1;
  }
  return false;
}

export function extractRemoteUrlsFromSrcset(srcset: string): string[] {
  const out: string[] = [];
  if (!srcset || !srcset.trim()) return out;
  for (const candidate of srcset.split(",")) {
    const url = candidate.trim().split(/\s+/)[0] ?? "";
    if (/^https?:\/\//i.test(url)) {
      out.push(url);
    }
  }
  return out;
}

export function extractRemoteUrlsFromCss(styleAttr: string): string[] {
  const out: string[] = [];
  if (!styleAttr || !/url\s*\(/i.test(styleAttr)) return out;
  const regex = /url\(\s*(['"]?)(https?:\/\/[^'")\s]+)\1\s*\)/gi;
  let match: RegExpExecArray | null = regex.exec(styleAttr);
  while (match) {
    const url = (match[2] ?? "").trim();
    if (url) out.push(url);
    match = regex.exec(styleAttr);
  }
  return out;
}

export interface HtmlRemoteImageAnalysis {
  /** Non-tracker remote URLs (includes URLs used both as a pixel and as a normal image). */
  normalUrls: string[];
  /** Pure tracking-pixel URLs (never appear as a normal image anywhere in this HTML). */
  trackerUrls: string[];
  /** Union of normalUrls and trackerUrls. */
  allRemoteUrls: string[];
}

export function analyzeHtmlRemoteImages(
  html: string,
  blockTrackingPixels = true,
): HtmlRemoteImageAnalysis {
  const normalSet = new Set<string>();
  const trackerCandidateSet = new Set<string>();
  if (!html || !html.trim()) {
    return { normalUrls: [], trackerUrls: [], allRemoteUrls: [] };
  }
  try {
    const doc = new DOMParser().parseFromString(html, "text/html");
    const classify = (url: string, el: Element, isImg: boolean) => {
      const trimmed = url.trim();
      if (!/^https?:\/\//i.test(trimmed)) return;
      const isPixel =
        blockTrackingPixels &&
        ((isImg && isTinyTrackingImage(el)) ||
          isVisuallyHiddenElement(el) ||
          isKnownTrackingPixelUrl(trimmed));
      if (isPixel) {
        trackerCandidateSet.add(trimmed);
      } else {
        normalSet.add(trimmed);
      }
    };

    doc.querySelectorAll("img").forEach((img) => {
      const src = (img.getAttribute("src") ?? "").trim();
      if (src) classify(src, img, true);
      const srcset = img.getAttribute("srcset");
      if (srcset) {
        for (const u of extractRemoteUrlsFromSrcset(srcset)) {
          classify(u, img, true);
        }
      }
    });

    doc.querySelectorAll("source[srcset]").forEach((srcEl) => {
      const srcset = srcEl.getAttribute("srcset") ?? "";
      for (const u of extractRemoteUrlsFromSrcset(srcset)) {
        classify(u, srcEl, false);
      }
    });

    doc.querySelectorAll("[background]").forEach((el) => {
      const bg = (el.getAttribute("background") ?? "").trim();
      if (bg) classify(bg, el, false);
    });

    doc.querySelectorAll("[style]").forEach((el) => {
      const styleAttr = el.getAttribute("style") ?? "";
      for (const u of extractRemoteUrlsFromCss(styleAttr)) {
        classify(u, el, false);
      }
    });
  } catch {
    // ignore DOMParser errors
  }

  const trackerUrls = Array.from(trackerCandidateSet).filter((u) => !normalSet.has(u));
  const normalUrls = Array.from(normalSet);
  return {
    normalUrls,
    trackerUrls,
    allRemoteUrls: [...normalUrls, ...trackerUrls],
  };
}

/**
 * Strip tracking-pixel images, remote `srcset`, and remote CSS/HTML background URLs from
 * quoted HTML (used in reply/forward quote previews and inline quote editing) so tracking
 * pixels never fire when composing or quoting.
 */
export function stripTrackingPixelsFromHtml(
  html: string,
  blockTrackingPixels = true,
): string {
  if (!html || !html.trim() || !blockTrackingPixels) return html;
  try {
    const analysis = analyzeHtmlRemoteImages(html, true);
    const trackerSet = new Set(analysis.trackerUrls);
    const doc = new DOMParser().parseFromString(html, "text/html");

    doc.querySelectorAll("img").forEach((img) => {
      const src = (img.getAttribute("src") ?? "").trim();
      if (src && trackerSet.has(src)) {
        img.remove();
        return;
      }
      const srcset = img.getAttribute("srcset");
      if (srcset) {
        const urls = extractRemoteUrlsFromSrcset(srcset);
        if (urls.some((u) => trackerSet.has(u))) {
          img.removeAttribute("srcset");
        }
      }
    });

    doc.querySelectorAll("source[srcset]").forEach((srcEl) => {
      const srcset = srcEl.getAttribute("srcset") ?? "";
      if (extractRemoteUrlsFromSrcset(srcset).some((u) => trackerSet.has(u))) {
        srcEl.removeAttribute("srcset");
      }
    });

    doc.querySelectorAll("[background]").forEach((el) => {
      const bg = (el.getAttribute("background") ?? "").trim();
      if (bg && trackerSet.has(bg)) {
        el.removeAttribute("background");
      }
    });

    doc.querySelectorAll("[style]").forEach((el) => {
      const styleAttr = el.getAttribute("style") ?? "";
      if (!/url\s*\(/i.test(styleAttr)) return;
      const urls = extractRemoteUrlsFromCss(styleAttr);
      if (urls.some((u) => trackerSet.has(u))) {
        const cleaned = styleAttr
          .split(";")
          .filter((decl) => {
            const declUrls = extractRemoteUrlsFromCss(decl);
            return !declUrls.some((u) => trackerSet.has(u));
          })
          .join("; ")
          .trim();
        if (cleaned) el.setAttribute("style", cleaned);
        else el.removeAttribute("style");
      }
    });

    return doc.body.innerHTML;
  } catch {
    return html;
  }
}

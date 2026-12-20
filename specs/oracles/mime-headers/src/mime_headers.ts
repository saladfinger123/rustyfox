// Reference oracle for RustyFox Phase 2 rust-anything unit gate: mime-headers.
// Covers RFC 2047 (with GB18030 superset & cross-word multibyte coalescing),
// RFC 2231 continuation/percent-encoded filenames + Windows path sanitization,
// and RFC 3501 IMAP Modified UTF-7 folder names.

const RESERVED_WIN_NAMES = new Set([
  "CON", "PRN", "AUX", "NUL",
  "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9",
  "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
]);

function normalizeCharset(raw: string): string {
  const c = raw.trim().toLowerCase().replace(/_/g, "-");
  if (c === "gb2312" || c === "gbk" || c === "gb-2312" || c === "cp936" || c === "x-gbk" || c === "gb18030") {
    return "gb18030";
  }
  if (c === "utf8" || c === "utf-8") return "utf-8";
  if (c === "latin1" || c === "iso-8859-1" || c === "us-ascii" || c === "ascii" || c === "cp1252" || c === "windows-1252") {
    return "windows-1252";
  }
  if (c === "big5" || c === "cp950") return "big5";
  if (c === "shift-jis" || c === "shift_jis" || c === "sjis" || c === "cp932") return "shift_jis";
  return c;
}

function decodeBytesWithCharset(bytes: Uint8Array, charset: string): string {
  const norm = normalizeCharset(charset);
  try {
    return new TextDecoder(norm, { fatal: false }).decode(bytes);
  } catch {
    try {
      return new TextDecoder("utf-8", { fatal: true }).decode(bytes);
    } catch {
      return new TextDecoder("gb18030", { fatal: false }).decode(bytes);
    }
  }
}

function decodeQPayload(payload: string): Uint8Array {
  const out: number[] = [];
  for (let i = 0; i < payload.length; i++) {
    const ch = payload[i];
    if (ch === "_") {
      out.push(0x20);
    } else if (ch === "=" && i + 2 < payload.length) {
      const hex = payload.slice(i + 1, i + 3);
      if (/^[0-9A-Fa-f]{2}$/.test(hex)) {
        out.push(parseInt(hex, 16));
        i += 2;
      } else {
        out.push(0x3d);
      }
    } else {
      const code = payload.charCodeAt(i);
      out.push(code & 0xff);
    }
  }
  return new Uint8Array(out);
}

function decodeBPayload(payload: string): Uint8Array {
  const cleaned = payload.replace(/\s+/g, "");
  return new Uint8Array(Buffer.from(cleaned, "base64"));
}

const RFC2047_RE = /=\?([^?*\s]+)(?:\*[^?\s]*)?\?([BbQq])\?([^?\s]*)\?=/g;

export function decodeRfc2047Header(raw: string): string {
  const matches: Array<{ start: number; end: number; charset: string; bytes: Uint8Array }> = [];
  RFC2047_RE.lastIndex = 0;
  let m: RegExpExecArray | null;
  while ((m = RFC2047_RE.exec(raw)) !== null) {
    const charset = normalizeCharset(m[1]);
    const enc = m[2].toUpperCase();
    const payload = m[3];
    const bytes = enc === "B" ? decodeBPayload(payload) : decodeQPayload(payload);
    matches.push({ start: m.index, end: m.index + m[0].length, charset, bytes });
  }
  if (matches.length === 0) {
    return raw;
  }

  let out = "";
  let cursor = 0;
  let i = 0;
  while (i < matches.length) {
    const cur = matches[i];
    if (cur.start > cursor) {
      const between = raw.slice(cursor, cur.start);
      // RFC 2047 §6.2: drop linear whitespace only between two encoded words
      if (!(i > 0 && /^[ \t\r\n]+$/.test(between))) {
        out += between;
      }
    }

    // Coalesce adjacent same-charset encoded-words separated only by whitespace
    // so split multibyte UTF-8 / GB18030 sequences decode without U+FFFD.
    const chunks: Uint8Array[] = [cur.bytes];
    let lastEnd = cur.end;
    let j = i + 1;
    while (j < matches.length) {
      const gap = raw.slice(lastEnd, matches[j].start);
      if (/^[ \t\r\n]*$/.test(gap) && matches[j].charset === cur.charset) {
        chunks.push(matches[j].bytes);
        lastEnd = matches[j].end;
        j++;
      } else {
        break;
      }
    }

    let totalLen = 0;
    for (const c of chunks) totalLen += c.length;
    const merged = new Uint8Array(totalLen);
    let offset = 0;
    for (const c of chunks) {
      merged.set(c, offset);
      offset += c.length;
    }
    out += decodeBytesWithCharset(merged, cur.charset);
    cursor = lastEnd;
    i = j;
  }

  if (cursor < raw.length) {
    out += raw.slice(cursor);
  }
  return out;
}

function percentDecodeToBytes(input: string): Uint8Array {
  const out: number[] = [];
  for (let i = 0; i < input.length; i++) {
    if (input[i] === "%" && i + 2 < input.length) {
      const hex = input.slice(i + 1, i + 3);
      if (/^[0-9A-Fa-f]{2}$/.test(hex)) {
        out.push(parseInt(hex, 16));
        i += 2;
        continue;
      }
    }
    const encoded = new TextEncoder().encode(input[i]);
    for (const b of encoded) out.push(b);
  }
  return new Uint8Array(out);
}

function sanitizeWindowsFilename(name: string): string {
  // Strip any directory component first
  const base = name.split(/[/\\]/).pop() ?? "";
  let cleaned = "";
  for (let i = 0; i < base.length; i++) {
    const code = base.charCodeAt(i);
    const ch = base[i];
    if (code < 0x20 || code === 0x7f || '<>:"/\\|?*'.includes(ch)) {
      cleaned += "_";
    } else {
      cleaned += ch;
    }
  }
  cleaned = cleaned.replace(/\.{2,}/g, "_").trim().replace(/[. ]+$/g, "");
  if (cleaned.length === 0) {
    return "attachment";
  }
  const dotIdx = cleaned.indexOf(".");
  const stem = (dotIdx >= 0 ? cleaned.slice(0, dotIdx) : cleaned).toUpperCase();
  if (RESERVED_WIN_NAMES.has(stem)) {
    cleaned = "_" + cleaned;
  }
  return cleaned;
}

function parseHeaderParams(headerValue: string): Map<string, string> {
  const params = new Map<string, string>();
  let i = 0;
  const n = headerValue.length;
  // Skip leading token before first ';'
  const firstSemi = headerValue.indexOf(";");
  if (firstSemi < 0) return params;
  i = firstSemi + 1;

  while (i < n) {
    while (i < n && /[\s;]/.test(headerValue[i])) i++;
    if (i >= n) break;
    const keyStart = i;
    while (i < n && headerValue[i] !== "=" && headerValue[i] !== ";") i++;
    const key = headerValue.slice(keyStart, i).trim().toLowerCase();
    if (i >= n || headerValue[i] !== "=") continue;
    i++; // skip '='
    while (i < n && /\s/.test(headerValue[i])) i++;
    let val = "";
    if (i < n && headerValue[i] === '"') {
      i++;
      while (i < n && headerValue[i] !== '"') {
        if (headerValue[i] === "\\" && i + 1 < n) {
          i++;
          val += headerValue[i];
        } else {
          val += headerValue[i];
        }
        i++;
      }
      if (i < n && headerValue[i] === '"') i++;
    } else {
      const valStart = i;
      while (i < n && headerValue[i] !== ";") i++;
      val = headerValue.slice(valStart, i).trim();
    }
    if (key.length > 0 && !params.has(key)) {
      params.set(key, val);
    }
  }
  return params;
}

function extractParamValue(params: Map<string, string>, baseName: string): string | null {
  // 1. Direct RFC 2231 ext-value: filename*=charset'lang'value
  const extKey = baseName + "*";
  if (params.has(extKey)) {
    const raw = params.get(extKey)!;
    const firstQuote = raw.indexOf("'");
    const secondQuote = firstQuote >= 0 ? raw.indexOf("'", firstQuote + 1) : -1;
    if (firstQuote >= 0 && secondQuote > firstQuote) {
      const charset = raw.slice(0, firstQuote) || "utf-8";
      const encoded = raw.slice(secondQuote + 1);
      return decodeBytesWithCharset(percentDecodeToBytes(encoded), charset);
    }
    return decodeRfc2047Header(raw);
  }

  // 2. Numbered RFC 2231 continuations: filename*0* / filename*0
  const sections: Array<{ idx: number; extended: boolean; value: string }> = [];
  const prefix = baseName + "*";
  for (const [k, v] of params.entries()) {
    if (!k.startsWith(prefix)) continue;
    const rest = k.slice(prefix.length);
    const m = /^(\d+)(\*?)$/.exec(rest);
    if (m) {
      sections.push({ idx: parseInt(m[1], 10), extended: m[2] === "*", value: v });
    }
  }
  if (sections.length > 0) {
    sections.sort((a, b) => a.idx - b.idx);
    let charset = "utf-8";
    const byteChunks: Uint8Array[] = [];
    for (let idx = 0; idx < sections.length; idx++) {
      const sec = sections[idx];
      let text = sec.value;
      if (idx === 0 && sec.extended) {
        const q1 = text.indexOf("'");
        const q2 = q1 >= 0 ? text.indexOf("'", q1 + 1) : -1;
        if (q1 >= 0 && q2 > q1) {
          charset = text.slice(0, q1) || "utf-8";
          text = text.slice(q2 + 1);
        }
      }
      if (sec.extended) {
        byteChunks.push(percentDecodeToBytes(text));
      } else {
        byteChunks.push(new TextEncoder().encode(text));
      }
    }
    let total = 0;
    for (const b of byteChunks) total += b.length;
    const merged = new Uint8Array(total);
    let off = 0;
    for (const b of byteChunks) {
      merged.set(b, off);
      off += b.length;
    }
    return decodeBytesWithCharset(merged, charset);
  }

  // 3. Plain filename="..." (may contain RFC 2047 encoded words)
  if (params.has(baseName)) {
    return decodeRfc2047Header(params.get(baseName)!);
  }
  return null;
}

export function decodeRfc2231Filename(headerValue: string): string {
  const params = parseHeaderParams(headerValue);
  const raw = extractParamValue(params, "filename") ?? extractParamValue(params, "name") ?? "";
  return sanitizeWindowsFilename(raw);
}

const MUTF7_ALPHA = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+,";

function decodeMutf7Chunk(chunk: string): string {
  let bits = 0;
  let bitCount = 0;
  const bytes: number[] = [];
  for (let i = 0; i < chunk.length; i++) {
    const val = MUTF7_ALPHA.indexOf(chunk[i]);
    if (val < 0) return "&" + chunk + "-";
    bits = (bits << 6) | val;
    bitCount += 6;
    if (bitCount >= 8) {
      bitCount -= 8;
      bytes.push((bits >> bitCount) & 0xff);
    }
  }
  if (bytes.length % 2 !== 0) {
    // Trailing zero padding bits must leave even UTF-16BE byte count
    bytes.pop();
  }
  let out = "";
  for (let i = 0; i + 1 < bytes.length; i += 2) {
    const unit = (bytes[i] << 8) | bytes[i + 1];
    out += String.fromCharCode(unit);
  }
  return out;
}

export function decodeMutf7Folder(encoded: string): string {
  let out = "";
  let i = 0;
  const n = encoded.length;
  while (i < n) {
    if (encoded[i] !== "&") {
      out += encoded[i];
      i++;
      continue;
    }
    const dash = encoded.indexOf("-", i + 1);
    if (dash < 0) {
      out += encoded.slice(i);
      break;
    }
    if (dash === i + 1) {
      out += "&";
      i = dash + 1;
      continue;
    }
    const chunk = encoded.slice(i + 1, dash);
    out += decodeMutf7Chunk(chunk);
    i = dash + 1;
  }
  return out;
}

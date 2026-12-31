// Reference oracle for RustyFox Phase 2 / Stage 1 rust-anything unit gate: search-query.
// Parses RustyFox search DSL into deterministic JSON AST with CJK dual-path
// routing (>=3 chars -> FTS5 trigram, 1-2 chars -> normalized LIKE fallback),
// flexible/relative dates, Chinese colon & full-width normalization, attachment &
// size operators, structured warnings, and builds injection-safe SQLite FTS5 trigram
// MATCH expressions.

interface SearchWarning {
  kind: "invalid_value" | "unsupported_negation" | "unsupported_operator";
  raw: string;
  operator: string | null;
  value: string | null;
}

interface ParsedQuery {
  from: string[];
  exclude_from: string[];
  to: string[];
  cc: string[];
  subject: string[];
  folder: string | null;
  label: string | null;
  has_attachment: boolean | null;
  is_unread: boolean | null;
  is_starred: boolean | null;
  before: string | null;
  after: string | null;
  fts_terms: string[];
  short_terms: string[];
  exclude_terms: string[];
  filenames: string[];
  filetypes: string[];
  larger: string | null;
  larger_bytes: number | null;
  smaller: string | null;
  smaller_bytes: number | null;
  ordered_keywords: string[];
  warnings: SearchWarning[];
  has_blocking_error: boolean;
}

const MAX_SEARCH_TERMS = 64;
const MAX_SIZE_BYTES = 100 * 1024 * 1024 * 1024;

function isJsWs(ch: string): boolean {
  return /\s/.test(ch);
}

function normalizeFullwidthChar(ch: string): string {
  const cp = ch.codePointAt(0);
  if (cp === undefined) return ch;
  if (
    (cp >= 0xff10 && cp <= 0xff19) ||
    (cp >= 0xff21 && cp <= 0xff3a) ||
    (cp >= 0xff41 && cp <= 0xff5a)
  ) {
    return String.fromCodePoint(cp - 0xfee0);
  }
  if (cp === 0xff0d) return "-";
  if (cp === 0xff3f) return "_";
  return ch;
}

function normalizeFullwidthAlnum(s: string): string {
  let out = "";
  for (const ch of s) {
    out += normalizeFullwidthChar(ch);
  }
  return out;
}

function tokenize(input: string): string[] {
  const chars = Array.from(input);
  const n = chars.length;
  const tokens: string[] = [];
  let i = 0;
  while (i < n) {
    while (i < n && isJsWs(chars[i])) i++;
    if (i >= n) break;
    let tok = "";
    let inQuote = false;
    while (i < n) {
      const ch = chars[i];
      if (inQuote && ch === "\\" && i + 1 < n && (chars[i + 1] === '"' || chars[i + 1] === "\\")) {
        tok += ch + chars[i + 1];
        i += 2;
      } else if (ch === '"') {
        inQuote = !inQuote;
        tok += ch;
        i++;
      } else if (!inQuote && isJsWs(ch)) {
        break;
      } else {
        tok += ch;
        i++;
      }
    }
    if (tok.length > 0) tokens.push(tok);
  }
  return tokens;
}

function stripOuterQuotesUnescape(s: string): string {
  if (s.length >= 2 && s.startsWith('"') && s.endsWith('"')) {
    const inner = Array.from(s.slice(1, -1));
    let out = "";
    for (let i = 0; i < inner.length; i++) {
      if (inner[i] === "\\" && i + 1 < inner.length && (inner[i + 1] === '"' || inner[i + 1] === "\\")) {
        out += inner[i + 1];
        i++;
      } else {
        out += inner[i];
      }
    }
    return out;
  }
  return s;
}

function charCount(s: string): number {
  let count = 0;
  for (const _ of s) count++;
  return count;
}

function isLeapYear(year: number): boolean {
  return (year % 4 === 0 && year % 100 !== 0) || year % 400 === 0;
}

function daysInMonth(year: number, month: number): number {
  switch (month) {
    case 1:
    case 3:
    case 5:
    case 7:
    case 8:
    case 10:
    case 12:
      return 31;
    case 4:
    case 6:
    case 9:
    case 11:
      return 30;
    case 2:
      return isLeapYear(year) ? 29 : 28;
    default:
      return 0;
  }
}

function normalizeDateCondition(raw: string): string | null {
  const norm = normalizeFullwidthAlnum(raw.trim());
  if (!norm) return null;

  const relMatch = /^(\d+)([dwmyDWMY])$/.exec(norm);
  if (relMatch) {
    const n = Number.parseInt(relMatch[1], 10);
    const unit = relMatch[2].toLowerCase();
    const maxN = unit === "d" ? 36500 : unit === "w" ? 5200 : unit === "m" ? 1200 : 100;
    if (Number.isSafeInteger(n) && n >= 1 && n <= maxN) {
      return `${n}${unit}`;
    }
    return null;
  }

  const sep = norm.includes("-") && !norm.includes("/")
    ? "-"
    : norm.includes("/") && !norm.includes("-")
      ? "/"
      : null;
  if (!sep) return null;
  const parts = norm.split(sep);
  if (parts.length !== 3) return null;
  const [yStr, mStr, dStr] = parts;
  if (!/^\d{4}$/.test(yStr) || !/^\d{1,2}$/.test(mStr) || !/^\d{1,2}$/.test(dStr)) {
    return null;
  }
  const year = Number.parseInt(yStr, 10);
  const month = Number.parseInt(mStr, 10);
  const day = Number.parseInt(dStr, 10);
  if (year < 1 || year > 9999 || month < 1 || month > 12) return null;
  if (day < 1 || day > daysInMonth(year, month)) return null;
  return `${String(year).padStart(4, "0")}-${String(month).padStart(2, "0")}-${String(day).padStart(2, "0")}`;
}

function normalizeFiletypeValue(raw: string): string | null {
  const norm = normalizeFullwidthAlnum(raw.trim()).replace(/^\.+/, "");
  if (!norm) return null;
  const lower = norm.toLowerCase();
  if (lower === "pdf") return "pdf";
  if (lower === "word") return "word";
  if (lower === "excel" || lower === "sheet" || lower === "表格") return "excel";
  if (lower === "ppt" || lower === "powerpoint" || lower === "slides" || lower === "演示" || lower === "幻灯片") {
    return "ppt";
  }
  if (lower === "image" || lower === "img" || lower === "图片") return "image";
  if (lower === "archive" || lower === "compressed" || lower === "压缩包") return "archive";
  if (lower === "document" || lower === "文档") return "document";
  if (/^[a-z0-9]{1,16}$/.test(lower)) return lower;
  return null;
}

function parseSizeCondition(raw: string): [string, number] | null {
  const norm = normalizeFullwidthAlnum(raw.trim());
  if (!norm) return null;
  const m = /^(\d+(?:\.\d+)?)\s*([a-zA-Z]*)$/.exec(norm);
  if (!m) return null;
  const numStr = m[1];
  const unitRaw = m[2].toLowerCase();
  let multiplier: number;
  let canonUnit: string;
  if (unitRaw === "" || unitRaw === "b") {
    multiplier = 1;
    canonUnit = "B";
  } else if (unitRaw === "k" || unitRaw === "kb") {
    multiplier = 1024;
    canonUnit = "K";
  } else if (unitRaw === "m" || unitRaw === "mb") {
    multiplier = 1024 * 1024;
    canonUnit = "M";
  } else if (unitRaw === "g" || unitRaw === "gb") {
    multiplier = 1024 * 1024 * 1024;
    canonUnit = "G";
  } else {
    return null;
  }

  let sizeBytes: number;
  if (numStr.includes(".")) {
    const [intS, fracS] = numStr.split(".");
    if (fracS.length > 6) return null;
    const intVal = BigInt(intS);
    const fracVal = BigInt(fracS);
    const scale = 10n ** BigInt(fracS.length);
    const mult = BigInt(multiplier);
    const total = intVal * mult + (fracVal * mult + scale / 2n) / scale;
    if (total <= 0n || total > BigInt(MAX_SIZE_BYTES)) return null;
    sizeBytes = Number(total);
  } else {
    const total = BigInt(numStr) * BigInt(multiplier);
    if (total <= 0n || total > BigInt(MAX_SIZE_BYTES)) return null;
    sizeBytes = Number(total);
  }

  let cleanNum: string;
  if (numStr.includes(".")) {
    const [intS, fracS] = numStr.split(".");
    const intPart = intS.replace(/^0+/, "") || "0";
    const fracPart = fracS.replace(/0+$/, "");
    cleanNum = fracPart ? `${intPart}.${fracPart}` : intPart;
  } else {
    cleanNum = numStr.replace(/^0+/, "") || "0";
  }
  return [`${cleanNum}${canonUnit}`, sizeBytes];
}

const KNOWN_OPERATORS = new Set([
  "from",
  "to",
  "cc",
  "subject",
  "folder",
  "label",
  "has",
  "is",
  "before",
  "after",
  "filename",
  "filetype",
  "larger",
  "smaller",
]);

const NON_OPERATOR_PREFIXES = new Set([
  "re",
  "fw",
  "fwd",
  "aw",
  "sv",
  "rv",
  "http",
  "https",
  "ftp",
  "ftps",
  "mailto",
  "tel",
  "data",
  "file",
  "ws",
  "wss",
  "cid",
  "urn",
  "about",
  "ssh",
  "git",
  "s3",
  "chrome",
  "edge",
  "javascript",
]);

function isSuspectedUnsupportedOperator(key: string, rawVal: string): boolean {
  if (!rawVal) return false;
  if (rawVal.startsWith("//") || rawVal.startsWith(":") || rawVal.startsWith("\\")) {
    return false;
  }
  if (KNOWN_OPERATORS.has(key) || NON_OPERATOR_PREFIXES.has(key)) return false;
  return /^[a-z][a-z_]{1,19}$/.test(key);
}

export function parseSearchQueryJson(input: string): string {
  const result: ParsedQuery = {
    from: [],
    exclude_from: [],
    to: [],
    cc: [],
    subject: [],
    folder: null,
    label: null,
    has_attachment: null,
    is_unread: null,
    is_starred: null,
    before: null,
    after: null,
    fts_terms: [],
    short_terms: [],
    exclude_terms: [],
    filenames: [],
    filetypes: [],
    larger: null,
    larger_bytes: null,
    smaller: null,
    smaller_bytes: null,
    ordered_keywords: [],
    warnings: [],
    has_blocking_error: false,
  };

  for (const rawTok of tokenize(input)) {
    let negated = false;
    let tok = rawTok;
    if (tok.startsWith("-") && tok.length > 1) {
      negated = true;
      tok = tok.slice(1);
    }

    const asciiColon = tok.indexOf(":");
    const fullColon = tok.indexOf("\uFF1A");
    let sepPos = -1;
    if (asciiColon > 0 && fullColon > 0) {
      sepPos = Math.min(asciiColon, fullColon);
    } else if (asciiColon > 0) {
      sepPos = asciiColon;
    } else if (fullColon > 0) {
      sepPos = fullColon;
    }

    if (sepPos > 0 && !tok.startsWith('"')) {
      const key = normalizeFullwidthAlnum(tok.slice(0, sepPos)).toLowerCase();
      const rawValPart = tok.slice(sepPos + 1);
      const valNorm = normalizeFullwidthAlnum(stripOuterQuotesUnescape(rawValPart).trim());

      if (KNOWN_OPERATORS.has(key)) {
        if (!valNorm) {
          result.warnings.push({
            kind: "invalid_value",
            raw: rawTok,
            operator: key,
            value: null,
          });
          result.has_blocking_error = true;
          continue;
        }
        if (key === "from") {
          (negated ? result.exclude_from : result.from).push(valNorm.toLowerCase());
        } else if (key === "to") {
          if (negated) {
            result.warnings.push({ kind: "unsupported_negation", raw: rawTok, operator: key, value: valNorm });
            result.has_blocking_error = true;
          } else {
            result.to.push(valNorm.toLowerCase());
          }
        } else if (key === "cc") {
          if (negated) {
            result.warnings.push({ kind: "unsupported_negation", raw: rawTok, operator: key, value: valNorm });
            result.has_blocking_error = true;
          } else {
            result.cc.push(valNorm.toLowerCase());
          }
        } else if (key === "subject") {
          if (negated) {
            result.warnings.push({ kind: "unsupported_negation", raw: rawTok, operator: key, value: valNorm });
            result.has_blocking_error = true;
          } else {
            result.subject.push(valNorm);
          }
        } else if (key === "folder") {
          if (negated) {
            result.warnings.push({ kind: "unsupported_negation", raw: rawTok, operator: key, value: valNorm });
            result.has_blocking_error = true;
          } else {
            result.folder = valNorm;
          }
        } else if (key === "label") {
          if (negated) {
            result.warnings.push({ kind: "unsupported_negation", raw: rawTok, operator: key, value: valNorm });
            result.has_blocking_error = true;
          } else {
            result.label = valNorm;
          }
        } else if (key === "has") {
          if (valNorm.toLowerCase() === "attachment") {
            result.has_attachment = !negated;
          } else {
            result.warnings.push({ kind: "invalid_value", raw: rawTok, operator: key, value: valNorm });
            result.has_blocking_error = true;
          }
        } else if (key === "is") {
          const lv = valNorm.toLowerCase();
          if (lv === "unread") {
            result.is_unread = !negated;
          } else if (lv === "read") {
            result.is_unread = negated;
          } else if (lv === "starred" || lv === "flagged") {
            result.is_starred = !negated;
          } else {
            result.warnings.push({ kind: "invalid_value", raw: rawTok, operator: key, value: valNorm });
            result.has_blocking_error = true;
          }
        } else if (key === "before" || key === "after") {
          if (negated) {
            result.warnings.push({ kind: "unsupported_negation", raw: rawTok, operator: key, value: valNorm });
            result.has_blocking_error = true;
          } else {
            const canon = normalizeDateCondition(valNorm);
            if (canon !== null) {
              if (key === "before") result.before = canon;
              else result.after = canon;
            } else {
              result.warnings.push({ kind: "invalid_value", raw: rawTok, operator: key, value: valNorm });
              result.has_blocking_error = true;
            }
          }
        } else if (key === "filename") {
          if (negated) {
            result.warnings.push({ kind: "unsupported_negation", raw: rawTok, operator: key, value: valNorm });
            result.has_blocking_error = true;
          } else {
            result.filenames.push(valNorm);
          }
        } else if (key === "filetype") {
          if (negated) {
            result.warnings.push({ kind: "unsupported_negation", raw: rawTok, operator: key, value: valNorm });
            result.has_blocking_error = true;
          } else {
            const canon = normalizeFiletypeValue(valNorm);
            if (canon !== null) {
              result.filetypes.push(canon);
            } else {
              result.warnings.push({ kind: "invalid_value", raw: rawTok, operator: key, value: valNorm });
              result.has_blocking_error = true;
            }
          }
        } else if (key === "larger" || key === "smaller") {
          if (negated) {
            result.warnings.push({ kind: "unsupported_negation", raw: rawTok, operator: key, value: valNorm });
            result.has_blocking_error = true;
          } else {
            const parsedSize = parseSizeCondition(valNorm);
            if (parsedSize !== null) {
              if (key === "larger") {
                result.larger = parsedSize[0];
                result.larger_bytes = parsedSize[1];
              } else {
                result.smaller = parsedSize[0];
                result.smaller_bytes = parsedSize[1];
              }
            } else {
              result.warnings.push({ kind: "invalid_value", raw: rawTok, operator: key, value: valNorm });
              result.has_blocking_error = true;
            }
          }
        }
        continue;
      } else if (isSuspectedUnsupportedOperator(key, rawValPart)) {
        result.warnings.push({
          kind: "unsupported_operator",
          raw: rawTok,
          operator: key,
          value: valNorm || null,
        });
        if (negated) {
          result.has_blocking_error = true;
          continue;
        }
      }
    }

    const term = normalizeFullwidthAlnum(stripOuterQuotesUnescape(tok).trim());
    if (term.length === 0) continue;
    const totalTerms =
      result.fts_terms.length + result.short_terms.length + result.exclude_terms.length;
    if (totalTerms >= MAX_SEARCH_TERMS) break;
    const cleanFts = term.replace(/[\x00-\x1f]/g, " ").trim();
    if (negated) {
      result.exclude_terms.push(term);
    } else if (charCount(cleanFts) >= 3) {
      result.ordered_keywords.push(cleanFts);
      result.fts_terms.push(cleanFts);
    } else if (cleanFts.length > 0) {
      result.ordered_keywords.push(cleanFts);
      result.short_terms.push(cleanFts);
    }
  }

  return JSON.stringify(result);
}

export function compileFts5TrigramMatch(termsJson: string): string {
  let parsed: unknown;
  try {
    parsed = JSON.parse(termsJson);
  } catch {
    return "";
  }
  if (!Array.isArray(parsed)) return "";
  const parts: string[] = [];
  for (const item of parsed) {
    if (typeof item !== "string") continue;
    const cleaned = item.replace(/[\x00-\x1f]/g, " ").trim();
    if (charCount(cleaned) < 3) continue;
    const escaped = cleaned.replace(/"/g, '""');
    parts.push('"' + escaped + '"');
  }
  return parts.join(" AND ");
}

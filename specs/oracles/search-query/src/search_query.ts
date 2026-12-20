// Reference oracle for RustyFox Phase 2 rust-anything unit gate: search-query.
// Parses Foxmail/RustyFox search DSL into deterministic JSON AST with CJK dual-path
// routing (>=3 chars -> FTS5 trigram, 1-2 chars -> normalized LIKE fallback) and
// builds injection-safe SQLite FTS5 trigram MATCH expressions.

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
}

function tokenize(input: string): string[] {
  const tokens: string[] = [];
  let i = 0;
  const n = input.length;
  while (i < n) {
    while (i < n && /\s/.test(input[i])) i++;
    if (i >= n) break;
    let tok = "";
    let inQuote = false;
    while (i < n) {
      const ch = input[i];
      if (ch === '"') {
        inQuote = !inQuote;
        tok += ch;
        i++;
      } else if (!inQuote && /\s/.test(ch)) {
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

function stripOuterQuotes(s: string): string {
  if (s.length >= 2 && s.startsWith('"') && s.endsWith('"')) {
    return s.slice(1, -1);
  }
  return s;
}

function charCount(s: string): number {
  let count = 0;
  for (const _ of s) count++;
  return count;
}

function isIsoDate(s: string): boolean {
  return /^\d{4}-\d{2}-\d{2}$/.test(s);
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
  };

  for (const rawTok of tokenize(input)) {
    let negated = false;
    let tok = rawTok;
    if (tok.startsWith("-") && tok.length > 1) {
      negated = true;
      tok = tok.slice(1);
    }

    const colon = tok.indexOf(":");
    if (colon > 0 && !tok.startsWith('"')) {
      const key = tok.slice(0, colon).toLowerCase();
      const val = stripOuterQuotes(tok.slice(colon + 1)).trim();
      if (val.length > 0) {
        if (key === "from") {
          (negated ? result.exclude_from : result.from).push(val.toLowerCase());
          continue;
        }
        if (key === "to" && !negated) {
          result.to.push(val.toLowerCase());
          continue;
        }
        if (key === "cc" && !negated) {
          result.cc.push(val.toLowerCase());
          continue;
        }
        if (key === "subject" && !negated) {
          result.subject.push(val);
          continue;
        }
        if (key === "folder" && !negated) {
          result.folder = val;
          continue;
        }
        if (key === "label" && !negated) {
          result.label = val;
          continue;
        }
        if (key === "has" && val.toLowerCase() === "attachment") {
          result.has_attachment = !negated;
          continue;
        }
        if (key === "is") {
          const lv = val.toLowerCase();
          if (lv === "unread") {
            result.is_unread = !negated;
            continue;
          }
          if (lv === "read") {
            result.is_unread = negated;
            continue;
          }
          if (lv === "starred" || lv === "flagged") {
            result.is_starred = !negated;
            continue;
          }
        }
        if (key === "before" && !negated && isIsoDate(val)) {
          result.before = val;
          continue;
        }
        if (key === "after" && !negated && isIsoDate(val)) {
          result.after = val;
          continue;
        }
      }
    }

    const term = stripOuterQuotes(tok).trim();
    if (term.length === 0) continue;
    if (negated) {
      result.exclude_terms.push(term);
    } else if (charCount(term) >= 3) {
      result.fts_terms.push(term);
    } else {
      result.short_terms.push(term);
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

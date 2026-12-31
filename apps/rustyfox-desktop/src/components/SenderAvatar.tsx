/**
 * Pure local deterministic sender monogram avatar.
 * Never fetches remote images or leaks sender addresses; uses a fast DJB2 hash
 * to assign one of eight muted editorial tones so virtualized mail rows stay 60fps.
 */

const AVATAR_TONE_COUNT = 8;

export function getSenderAvatarTone(seed: string): number {
  const clean = seed.trim().toLowerCase();
  if (!clean) return 0;
  let hash = 5381;
  for (let i = 0; i < clean.length; i += 1) {
    hash = (((hash << 5) + hash) + clean.charCodeAt(i)) >>> 0;
  }
  return hash % AVATAR_TONE_COUNT;
}

export function getSenderInitials(fromName?: string | null, fromAddr?: string | null): string {
  const rawName = (fromName ?? "")
    .replace(/^["'\s]+|["'\s]+$/g, "")
    .split(/[·|｜(（[<]/)[0]
    ?.trim() ?? "";

  if (rawName) {
    const firstChar = Array.from(rawName)[0] ?? "";
    if (/[\u3400-\u9fff\u3040-\u30ff\uac00-\ud7af]/.test(firstChar)) {
      return firstChar;
    }
    const words = rawName.split(/[\s._-]+/).filter(Boolean);
    if (words.length >= 2) {
      return `${(words[0][0] ?? "").toUpperCase()}${(words[1][0] ?? "").toUpperCase()}`;
    }
    const letters = rawName.replace(/[^A-Za-z0-9]/g, "");
    if (letters.length >= 2) {
      return letters.slice(0, 2).toUpperCase();
    }
    if (firstChar) return firstChar.toUpperCase();
  }

  const localPart = (fromAddr ?? "").trim().split("@")[0] ?? "";
  const firstAlnum = localPart.replace(/[^A-Za-z0-9\u3400-\u9fff]/g, "")[0];
  return firstAlnum ? firstAlnum.toUpperCase() : "?";
}

interface SenderAvatarProps {
  name?: string | null;
  email?: string | null;
  size?: "sm" | "md" | "lg";
  className?: string;
}

export function SenderAvatar({ name, email, size = "md", className }: SenderAvatarProps) {
  const seed = (email && email.trim()) || (name && name.trim()) || "?";
  const tone = getSenderAvatarTone(seed);
  const initials = getSenderInitials(name, email);

  return (
    <span
      className={`rf-avatar rf-avatar-${size}${className ? ` ${className}` : ""}`}
      data-tone={tone}
      aria-hidden="true"
    >
      {initials}
    </span>
  );
}

interface BrandMarkProps {
  size?: number;
  className?: string;
}

/**
 * RustyFox canonical direction B brand emblem (.eml Fold Mark).
 * Strictly flat geometric polygons driven by Light/Dark CSS tokens.
 */
export function BrandMark({ size = 18, className }: BrandMarkProps) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 64 64"
      className={className}
      aria-hidden="true"
    >
      <polygon
        points="12,10 24.5,21 52,21 52,27 32,40 12,27"
        fill="var(--brand-sheet-top, #161616)"
      />
      <polygon
        points="39.5,18.5 52,9 52,18.5"
        fill="var(--brand-ear, #c2410c)"
      />
      <polygon
        points="12,30.5 32,43.5 52,30.5 52,54 12,54"
        fill="var(--brand-sheet-base, #161616)"
      />
    </svg>
  );
}

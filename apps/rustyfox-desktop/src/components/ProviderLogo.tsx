import { Archive, Globe } from "lucide-react";
import logo126 from "../assets/provider-logos/netease-126.png";
import logo139 from "../assets/provider-logos/cmcc-139.png";
import logo163 from "../assets/provider-logos/netease-163.png";
import logo189 from "../assets/provider-logos/telecom-189.png";
import logoSina from "../assets/provider-logos/sina-mail.png";
import logoSohu from "../assets/provider-logos/sohu-mail.png";
import logoVip163 from "../assets/provider-logos/netease-vip163.png";
import logoYeah from "../assets/provider-logos/netease-yeah.png";

export type ProviderLogoKind =
  | "qq"
  | "gmail"
  | "icloud"
  | "yahoo"
  | "fastmail"
  | "zoho"
  | "aliyun"
  | "outlook"
  | "netease_163"
  | "netease_126"
  | "netease_vip163"
  | "netease_yeah"
  | "cmcc_139"
  | "telecom_189"
  | "sina"
  | "sohu"
  | "local_archive"
  | "custom";

export interface ProviderLogoProps {
  imapHost?: string | null;
  kind?: "imap" | "local_archive";
  size?: number;
  /** Decorative by default when rendered alongside visible provider/account text. */
  decorative?: boolean;
  label?: string;
  className?: string;
}

const HOST_TO_LOGO_KIND: Record<string, ProviderLogoKind> = {
  "imap.qq.com": "qq",
  "imap.gmail.com": "gmail",
  "imap.mail.me.com": "icloud",
  "imap.mail.yahoo.com": "yahoo",
  "imap.fastmail.com": "fastmail",
  "imap.zoho.com": "zoho",
  "imap.zoho.com.cn": "zoho",
  "imap.aliyun.com": "aliyun",
  "outlook.office365.com": "outlook",
  "imap.163.com": "netease_163",
  "imap.126.com": "netease_126",
  "imap.vip.163.com": "netease_vip163",
  "imap.yeah.net": "netease_yeah",
  "imap.139.com": "cmcc_139",
  "imap.189.cn": "telecom_189",
  "imap.sina.com": "sina",
  "imap.sohu.com": "sohu",
};

const OFFICIAL_PNG_SRC: Partial<Record<ProviderLogoKind, string>> = {
  netease_163: logo163,
  netease_126: logo126,
  netease_vip163: logoVip163,
  netease_yeah: logoYeah,
  cmcc_139: logo139,
  telecom_189: logo189,
  sina: logoSina,
  sohu: logoSohu,
};

/**
 * Transparent-background official marks (dark/saturated strokes or dark elements)
 * that sit inside a uniform crisp white rounded tile so they remain immediately
 * legible in dark mode without altering official artwork or colors.
 * 139 and 189 already carry solid brand backgrounds and stay unboxed.
 */
const LIGHT_TILE_LOGO_KINDS = new Set<ProviderLogoKind>([
  "netease_163",
  "netease_126",
  "netease_vip163",
  "netease_yeah",
  "sina",
  "sohu",
]);

/**
 * Resolves the bundled local logo variant strictly by exact IMAP host match.
 * Unknown or MX-discovered hosts always resolve to the neutral "custom" icon.
 */
export function getProviderLogoKind(
  imapHost?: string | null,
  accountKind?: "imap" | "local_archive",
): ProviderLogoKind {
  if (accountKind === "local_archive") return "local_archive";
  if (!imapHost) return "custom";
  const normalized = imapHost.trim().toLowerCase();
  return HOST_TO_LOGO_KIND[normalized] ?? "custom";
}

export function ProviderLogo({
  imapHost,
  kind = "imap",
  size = 20,
  decorative = true,
  label,
  className,
}: ProviderLogoProps) {
  const logoKind = getProviderLogoKind(imapHost, kind);
  const a11yProps = decorative
    ? { "aria-hidden": true as const }
    : { role: "img" as const, "aria-label": label ?? logoKind };

  const wrapperClass = ["rf-provider-logo", className].filter(Boolean).join(" ");
  const boxStyle = { width: size, height: size };

  if (logoKind === "local_archive") {
    const iconSize = Math.max(10, Math.round(size * 0.65));
    return (
      <span
        className={`${wrapperClass} rf-plogo-neutral`}
        style={boxStyle}
        data-provider-logo="local_archive"
        {...a11yProps}
      >
        <Archive size={iconSize} strokeWidth={1.85} aria-hidden="true" />
      </span>
    );
  }

  if (logoKind === "custom") {
    const iconSize = Math.max(10, Math.round(size * 0.65));
    return (
      <span
        className={`${wrapperClass} rf-plogo-neutral`}
        style={boxStyle}
        data-provider-logo="custom"
        {...a11yProps}
      >
        <Globe size={iconSize} strokeWidth={1.85} aria-hidden="true" />
      </span>
    );
  }

  const pngSrc = OFFICIAL_PNG_SRC[logoKind];
  if (pngSrc) {
    const usesLightTile = LIGHT_TILE_LOGO_KINDS.has(logoKind);
    const tileRadius = Math.max(3, Math.round(size * 0.22));
    const tilePad = size <= 18 ? 1 : size <= 28 ? 2 : 3;
    const pngWrapperClass = usesLightTile
      ? `${wrapperClass} rf-plogo-light-tile`
      : wrapperClass;
    const pngWrapperStyle = usesLightTile
      ? { width: size, height: size, borderRadius: tileRadius, padding: tilePad }
      : boxStyle;
    return (
      <span
        className={pngWrapperClass}
        style={pngWrapperStyle}
        data-provider-logo={logoKind}
        data-logo-tile={usesLightTile ? "light" : undefined}
        {...a11yProps}
      >
        <img
          src={pngSrc}
          alt=""
          draggable={false}
          decoding="async"
          className="rf-provider-logo-img"
        />
      </span>
    );
  }

  return (
    <span
      className={wrapperClass}
      style={boxStyle}
      data-provider-logo={logoKind}
      {...a11yProps}
    >
      {logoKind === "qq" && (
        /* Source: Simple Icons v16.42.0 (simple-icons:qq), CC0-1.0 */
        <svg viewBox="0 0 24 24" width={size} height={size} focusable="false" aria-hidden="true">
          <path
            fill="var(--logo-qq)"
            d="M21.395 15.035a40 40 0 0 0-.803-2.264l-1.079-2.695c.001-.032.014-.562.014-.836C19.526 4.632 17.351 0 12 0S4.474 4.632 4.474 9.241c0 .274.013.804.014.836l-1.08 2.695a39 39 0 0 0-.802 2.264c-1.021 3.283-.69 4.643-.438 4.673c.54.065 2.103-2.472 2.103-2.472c0 1.469.756 3.387 2.394 4.771c-.612.188-1.363.479-1.845.835c-.434.32-.379.646-.301.778c.343.578 5.883.369 7.482.189c1.6.18 7.14.389 7.483-.189c.078-.132.132-.458-.301-.778c-.483-.356-1.233-.646-1.846-.836c1.637-1.384 2.393-3.302 2.393-4.771c0 0 1.563 2.537 2.103 2.472c.251-.03.581-1.39-.438-4.673"
          />
        </svg>
      )}
      {logoKind === "gmail" && (
        /* Source: SVG Logos (logos:google-gmail-2020), CC0-1.0 */
        <svg viewBox="0 0 256 193" width={size} height={size} focusable="false" aria-hidden="true">
          <path
            fill="#4285F4"
            d="M58.182 192.05V93.14L27.507 65.077L0 49.504v125.091c0 9.658 7.825 17.455 17.455 17.455z"
          />
          <path
            fill="#34A853"
            d="M197.818 192.05h40.727c9.659 0 17.455-7.826 17.455-17.455V49.505l-31.156 17.837l-27.026 25.798z"
          />
          <path
            fill="#EA4335"
            d="m58.182 93.14l-4.174-38.647l4.174-36.989L128 69.868l69.818-52.364l4.669 34.992l-4.669 40.644L128 145.504z"
          />
          <path
            fill="#FBBC04"
            d="M197.818 17.504V93.14L256 49.504V26.231c0-21.585-24.64-33.89-41.89-20.945z"
          />
          <path
            fill="#C5221F"
            d="m0 49.504l26.759 20.07L58.182 93.14V17.504L41.89 5.286C24.61-7.66 0 4.646 0 26.23z"
          />
        </svg>
      )}
      {logoKind === "icloud" && (
        /* Source: Simple Icons v16.42.0 (simple-icons:icloud), CC0-1.0 */
        <svg viewBox="0 0 24 24" width={size} height={size} focusable="false" aria-hidden="true">
          <path
            fill="var(--logo-icloud)"
            d="M13.762 4.29a6.51 6.51 0 0 0-5.669 3.332a3.6 3.6 0 0 0-1.558-.36a3.57 3.57 0 0 0-3.516 3A4.92 4.92 0 0 0 0 14.796a4.92 4.92 0 0 0 4.92 4.914a5 5 0 0 0 .617-.045h14.42c2.305-.272 4.041-2.258 4.043-4.589v-.009a4.594 4.594 0 0 0-3.727-4.508a6.51 6.51 0 0 0-6.511-6.27z"
          />
        </svg>
      )}
      {logoKind === "yahoo" && (
        /* Source: Material Design Icons (mdi:yahoo), Apache-2.0 */
        <svg viewBox="0 0 24 24" width={size} height={size} focusable="false" aria-hidden="true">
          <path
            fill="var(--logo-yahoo)"
            d="M10.5 7.59L8.16 13.2L5.85 7.59H2l4.29 9.64l-1.54 3.47H8.5l5.74-13.11zm4.5 5.14c-1.37 0-2.41 1.04-2.41 2.27c0 1.17 1 2.16 2.34 2.16c1.39 0 2.43-1.03 2.43-2.26c0-1.21-1-2.17-2.36-2.17m2.72-9.43l-3.83 8.59h4.28L22 3.3z"
          />
        </svg>
      )}
      {logoKind === "fastmail" && (
        /* Source: selfh.st/icons (selfhst:fastmail), CC-BY-4.0 */
        <svg viewBox="0 0 512 512" width={size} height={size} focusable="false" aria-hidden="true">
          <path
            fill="#69B3E7"
            d="M469.5 114.9c-.3-.3-.5-.5-.8-1L424 143.8c.3.3.5.5.8 1c21.1 31.9 33.4 70.2 33.4 111.2c0 111.7-90.5 202.2-202.2 202.2c-69.7 0-131.3-35.2-167.5-89c-.3-.3-.5-.8-.5-1l-44.8 29.9c.3.3.5.8.5 1C89.8 467.2 167.7 512 256 512c141.3 0 256-114.7 256-256c0-52.1-15.6-100.6-42.5-141.1"
          />
          <path
            fill="#0067B9"
            d="m43.2 398.1l44.6-29.7v-.3c-21.4-32.1-34-70.6-34-112.1c0-111.7 90.5-202.2 202.2-202.2c70.2 0 131.9 35.7 168.1 89.9l44.6-29.8c.1.1.1.2.2.3v-.3C423 45.3 344.8 0 256 0C114.7 0 0 114.7 0 256c0 52.6 15.8 101.3 43 142.1z"
          />
          <path
            fill="#FFC107"
            d="m256 256l-121.7-81.2V337c1.3-.8 2.3-1.5 0 0l76.4-23.6z"
          />
          <path
            fill="var(--logo-fastmail-ink)"
            d="M134.3 337h234.9c4.8 0 8.6-3.8 8.6-8.6V174.8z"
          />
        </svg>
      )}
      {logoKind === "zoho" && (
        /* Source: theSVG Color (thesvg-color:zohomail), MIT */
        <svg viewBox="0 0 1024 1024" width={size} height={size} focusable="false" aria-hidden="true">
          <path
            fill="#F9B21D"
            d="M811.1 690.3c-16.5 0-29.9-13.4-29.9-29.9V497.6c0-16.8-13.7-30.5-30.5-30.5H273.3c-16.8 0-30.5 13.7-30.5 30.5v34.1c0 16.5-13.4 29.9-29.9 29.9S183 548.2 183 531.7v-34.1c0-49.8 40.5-90.4 90.4-90.4h477.4c49.8 0 90.4 40.5 90.4 90.4v162.7c-.2 16.6-13.5 30-30.1 30"
          />
          <path
            fill="var(--logo-zoho-blue)"
            d="M932.1 1022.3H91.9c-49.8 0-90.4-40.5-90.4-90.4V693.2c0-16.5 13.4-29.9 29.9-29.9s29.9 13.4 29.9 29.9v238.7c0 16.8 13.7 30.5 30.5 30.5H932c16.8 0 30.5-13.7 30.5-30.5V425.4c0-9.4-4.2-18.1-11.6-23.9L531 68.2c-11.2-8.9-26.8-8.9-38 0L72.9 401.4c-7.3 5.8-11.6 14.5-11.6 23.9v102.4c0 11.3 6.2 21.6 16.2 27l420.1 223.4c9 4.8 19.7 4.8 28.7 0L797 633.9c14.6-7.8 32.7-2.2 40.5 12.3c7.8 14.6 2.2 32.7-12.3 40.5L554.5 830.9c-26.6 14.2-58.3 14.2-84.9 0L49.5 607.5c-29.6-15.7-47.9-46.3-47.9-79.8V425.3c0-27.7 12.5-53.5 34.2-70.8l420-333.2C471.7 8.7 491.7 1.7 512 1.7s40.3 7 56.2 19.6l420.1 333.3c21.7 17.2 34.2 43 34.2 70.8v506.5c-.1 49.8-40.6 90.4-90.4 90.4"
          />
        </svg>
      )}
      {logoKind === "aliyun" && (
        /* Source: Simple Icons v16.42.0 (simple-icons:alibabacloud), CC0-1.0 */
        <svg viewBox="0 0 24 24" width={size} height={size} focusable="false" aria-hidden="true">
          <path
            fill="#FF6A00"
            d="M3.996 4.517h5.291L8.01 6.324L4.153 7.506a1.67 1.67 0 0 0-1.165 1.601v5.786a1.67 1.67 0 0 0 1.165 1.6l3.857 1.183l1.277 1.807H3.996A3.996 3.996 0 0 1 0 15.487V8.513a3.996 3.996 0 0 1 3.996-3.996m16.008 0h-5.291l1.277 1.807l3.857 1.182c.715.227 1.17.889 1.165 1.601v5.786a1.67 1.67 0 0 1-1.165 1.6l-3.857 1.183l-1.277 1.807h5.291A3.996 3.996 0 0 0 24 15.487V8.513a3.996 3.996 0 0 0-3.996-3.996m-4.007 8.345H8.002v-1.804h7.995Z"
          />
        </svg>
      )}
      {logoKind === "outlook" && (
        /* Source: Material Design Icons (mdi:microsoft-outlook), Apache-2.0 */
        <svg viewBox="0 0 24 24" width={size} height={size} focusable="false" aria-hidden="true">
          <path
            fill="var(--logo-outlook)"
            d="M8.56 12.03q0 .38-.06.73q-.11.34-.3.62q-.2.27-.49.43q-.3.16-.71.16q-.42 0-.71-.17t-.48-.45t-.27-.63q-.09-.35-.09-.72q0-.36.09-.72q.08-.35.27-.63t.5-.45q.3-.17.72-.17q.43 0 .72.17q.3.18.48.46q.18.29.27.64q.06.36.06.73M22 12v7.81q0 .39-.27.69q-.28.25-.67.25H7.94q-.39 0-.67-.25q-.27-.3-.27-.69V17H2.83q-.33 0-.59-.24Q2 16.5 2 16.17V7.83q0-.33.24-.59Q2.5 7 2.83 7h5.42V4.13q0-.37.25-.63q.26-.25.63-.25h10.74q.37 0 .63.25q.25.26.25.63v6.91l1.04.6h.01q.08.06.14.16q.06.09.06.2m-5-6.87v2.5h2.5v-2.5M17 8.88v2.5h2.5v-2.5M17 12.63v1.52l2.54-1.52m-6.91-7.5v2.5h3.12v-2.5m-3.12 3.75v2.5h3.12v-2.5m-3.12 3.75v1.69l2.01 1.24l1.11-.66v-2.27M9.5 5.13V7h1.77q.06 0 .11.04V5.12M7 15.32q.73 0 1.32-.26q.58-.26.99-.71q.4-.45.6-1.07q.21-.62.22-1.34q0-.69-.21-1.29q-.2-.59-.6-1.03q-.39-.44-.95-.69q-.57-.25-1.29-.25q-.77 0-1.37.25q-.59.25-1 .7q-.41.46-.62 1.08q-.21.63-.21 1.37q0 .7.21 1.3q.22.59.62 1.02t.97.68q.58.24 1.32.24m1.25 4.18h10.32L12 15.4v.77q0 .33-.24.59q-.26.24-.59.24H8.25m12.5 2.39v-6.03l-4.92 2.95Z"
          />
        </svg>
      )}
    </span>
  );
}

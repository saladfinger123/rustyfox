# Email Provider Logos — Sources, Licenses & Trademark Notice

All email provider icons used in RustyFox Desktop (`apps/rustyfox-desktop/src/components/ProviderLogo.tsx`) are bundled locally as static, flat, script-free inline SVGs with zero runtime network requests and zero external asset references.

Mapping is keyed strictly by exact `imap_host` match. Unknown or MX-discovered hosts always render a neutral domain icon (`Globe` from `lucide-react`), and local archives render a neutral `Archive` icon.

## 1. Open-Source Brand Vector Sources

| `imap_host` | Provider | Source Library & Identifier | License |
| :--- | :--- | :--- | :--- |
| `imap.qq.com` | QQ Mail (also matched by secondary QQ domains) | [Simple Icons](https://github.com/simple-icons/simple-icons) v16.42.0 (`simple-icons:qq`) | CC0 1.0 Universal |
| `imap.gmail.com` | Gmail | [SVG Logos](https://github.com/gilbarbara/logos) (`logos:google-gmail-2020`) | CC0 1.0 Universal |
| `imap.mail.me.com` | iCloud Mail | [Simple Icons](https://github.com/simple-icons/simple-icons) v16.42.0 (`simple-icons:icloud`) | CC0 1.0 Universal |
| `imap.mail.yahoo.com` | Yahoo Mail | [Material Design Icons](https://github.com/Templarian/MaterialDesign) (`mdi:yahoo`) | Apache-2.0 |
| `imap.fastmail.com` | Fastmail | [selfh.st/icons](https://github.com/selfhst/icons) (`selfhst:fastmail`) | CC BY 4.0 (attribution: selfh.st/icons) |
| `imap.zoho.com`, `imap.zoho.com.cn` | Zoho Mail / Zoho Mail CN | [theSVG](https://github.com/glincker/thesvg) (`thesvg-color:zohomail`) | MIT |
| `imap.aliyun.com` | Aliyun Mail | [Simple Icons](https://github.com/simple-icons/simple-icons) v16.42.0 (`simple-icons:alibabacloud`) | CC0 1.0 Universal |
| `outlook.office365.com` | Outlook / Hotmail | [Material Design Icons](https://github.com/Templarian/MaterialDesign) (`mdi:microsoft-outlook`) | Apache-2.0 |

## 2. Unified-Style Monogram Fallbacks

The following built-in presets do not have a verified, license-clean flat mail mark in the open-source libraries above. Rather than drawing unofficial brand marks from memory, RustyFox renders unified rounded-square typographic monograms calibrated for Light and Dark surfaces:

| `imap_host` | Provider | Monogram |
| :--- | :--- | :--- |
| `imap.163.com` | NetEase 163 | `163` |
| `imap.126.com` | NetEase 126 | `126` |
| `imap.vip.163.com` | NetEase VIP 163 | `VIP` |
| `imap.yeah.net` | NetEase Yeah | `Y` |
| `imap.139.com` | China Mobile 139 | `139` |
| `imap.189.cn` | China Telecom 189 | `189` |
| `imap.sina.com` | Sina Mail | `S` |
| `imap.sohu.com` | Sohu Mail | `SH` |

## 3. Neutral Fallbacks

- **Unknown / Custom / MX-discovered hosts**: Neutral `Globe` icon (`lucide-react`, ISC License).
- **Local Archive accounts (`kind = "local_archive"`)**: Neutral `Archive` icon (`lucide-react`, ISC License).

## 4. Trademark & Affiliation Notice

All product names, logos, and brands are property of their respective owners. Their use in RustyFox is strictly for nominative identification of the email service an account connects to and does not imply endorsement, sponsorship, or affiliation.

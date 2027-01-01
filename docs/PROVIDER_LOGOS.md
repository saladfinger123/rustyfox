# Email Provider Logos — Sources, Licenses & Trademark Notice

All email provider icons used in RustyFox Desktop (`apps/rustyfox-desktop/src/components/ProviderLogo.tsx`) are bundled locally (either as static, flat, script-free inline SVGs or compact local RGBA PNGs under `apps/rustyfox-desktop/src/assets/provider-logos/`) with zero runtime network requests and zero external asset references.

Mapping is keyed strictly by exact `imap_host` match. Unknown or MX-discovered hosts always render a neutral domain icon (`Globe` from `lucide-react`), and local archives render a neutral `Archive` icon.

## 1. Open-Source Brand Vector Sources (SVG)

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

## 2. 官方网站取得、商标归原公司、非开源许可（Official Website Assets, Non-Open-Source）

The following 8 Chinese email providers do not publish open-source vector marks in the icon libraries above. Their official mail marks were extracted directly from each provider's own official webmail website/CDN (no redrawing or tracing from memory, and no parent-company or unrelated-product marks) and bundled locally as tightly cropped high-DPI PNGs (crisp at `24px` × 200% scaling). Transparent-background official marks (`163`, `126`, `VIP 163`, `Yeah`, `Sina`, `Sohu`) are rendered inside a uniform white rounded tile (`#FFFFFF`, with a `1px` hairline border in Light theme) so dark-red/dark-green/black official strokes stay legible in Dark theme without altering official artwork or colors; `139` and `189` carry their own solid brand backgrounds and stay unboxed. **These assets are NOT open-source licensed; copyright and trademark rights remain exclusively with each respective owner.**

| `imap_host` | Provider | Local Asset | Official Source URL | Resolution / Size |
| :--- | :--- | :--- | :--- | :--- |
| `imap.163.com` | NetEase 163 | `src/assets/provider-logos/netease-163.png` | Official `mail.163.com` login stylesheet (`https://mimg.127.net/p/freemail/index/unified/static/2026/css/style.52d41eed807f372e4154.css`, official red `163` mark) | `88×44` PNG (4.9 KB) |
| `imap.126.com` | NetEase 126 | `src/assets/provider-logos/netease-126.png` | Official `mail.126.com` login stylesheet (`https://mimg.127.net/p/freemail/index/unified/static/2026/css/style.f725ce8b2ece3e1a366f.css`, official green `126` mark) | `88×45` PNG (5.2 KB) |
| `imap.vip.163.com` | NetEase VIP 163 | `src/assets/provider-logos/netease-vip163.png` | Official `vip.163.com` logo (`https://mimg.127.net/vip/newindex/img/vip_logo.png`, official red envelope `VIP` mark) | `88×29` PNG (4.4 KB) |
| `imap.yeah.net` | NetEase Yeah | `src/assets/provider-logos/netease-yeah.png` | Official `www.yeah.net` login stylesheet (`https://mimg.127.net/p/freemail/index/unified/static/2026/css/style.374db7155d792da4f36f.css`, official red `yeah` mark) | `88×39` PNG (4.8 KB) |
| `imap.139.com` | China Mobile 139 | `src/assets/provider-logos/cmcc-139.png` | Official `mail.10086.cn` touch icon (`https://mail.10086.cn/apple-touch-icon.png`) | `72×72` PNG (9.2 KB) |
| `imap.189.cn` | China Telecom 189 | `src/assets/provider-logos/telecom-189.png` | Official `mail.189.cn` / `webmail30.189.cn` favicon (`https://189mail.dlife.cn/web/189mail/source/img/fav.ico`, 256×256 frame) | `72×72` PNG (4.3 KB) |
| `imap.sina.com` | Sina Mail | `src/assets/provider-logos/sina-mail.png` | Official `mail.sina.com.cn` retina logo (`https://mail.sina.com.cn/images/logoRetina.png`, official eye emblem) | `88×65` PNG (8.8 KB) |
| `imap.sohu.com` | Sohu Mail | `src/assets/provider-logos/sohu-mail.png` | Official `mail.sohu.com/fe/` logo (`https://1cbbb2d148753.cdn.sohucs.com/e0de4a/img/logo.d0358043.png`, official lightning-envelope emblem) | `90×90` PNG (10.9 KB) |

## 3. Neutral Fallbacks

- **Unknown / Custom / MX-discovered hosts**: Neutral `Globe` icon (`lucide-react`, ISC License).
- **Local Archive accounts (`kind = "local_archive"`)**: Neutral `Archive` icon (`lucide-react`, ISC License).

## 4. Trademark & Affiliation Notice

All product names, logos, and brands are property of their respective owners. Their use in RustyFox is strictly for nominative identification of the email service an account connects to and does not imply endorsement, sponsorship, or affiliation.

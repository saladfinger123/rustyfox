# RustyFox 分批推进计划：Mailcraft 对照后的改进项

- 日期：2026-12-27
- 基线：v0.2.1（`204fe78`），SQLite schema 版本 12
- 状态：已定案，可直接执行（决策见第 4 节，2026-12-27 拍板）
- 平台：仅 Windows 10/11（ARM64 与 x64）。开发、测试和 CI 都在 Windows 上完成
- 不在范围：POP3、腾讯企业邮箱、Graph / EWS / JMAP、完整日历、更换 UI 框架或存储格式、OAuth2、稍后提醒
- OAuth2：不做，仅微软的方案也不做；A4 只修正 Outlook 提示

## 0. 总览

| 批次 | 主题 | 项目 | 前置 | 体量 |
|---|---|---|---|---|
| v0.2.2 | 安全与一致性补丁 | A1–A4 | 无 | M |
| v0.3.0 | 同步加速、收发信告警、MCP 审批、`winmail.dat` | B1–B5 | A2、A3 | L |
| v0.3.x | 解析器健壮性测试、命令表、`.ics` 卡片 | C1–C3 | C1 依赖 A3、B5；C2、C3 无 | 每项 M，独立发布 |

体量：S 为单模块小改；M 跨 2–3 个 crate 或带迁移；L 为跨端改动，需要分多次提交。

依赖关系：

```text
A2 展示正文 ──> B4 审批窗口与 MCP 输出
A3 认证结果 ──> B3 发件人告警
B1 STATUS ────> B2 CONDSTORE（共用文件夹快照）
B3 收件人检查 ─> B4 审批窗口中的提示
A3、B5 ────────> C1 健壮性测试（覆盖新解析器）
A1、A4、C2、C3 可独立进行
```

与 `2026-12-26-reliability-interaction-motion-plan.md` 第 6 节的关系：那里已列出 CONDSTORE、邀请卡片、认证与钓鱼提示、稍后提醒。前三项由本计划细化并取代；稍后提醒按决策 4 取消，不再按原计划排期；定时发送、模板、备份恢复、性能索引、MCP 按 Agent 授权仍以原计划为准。

### 证据与约定

- 问题描述来自**读码**，没有运行复现。每项先写一个会失败的测试；测试不失败就停下来重新判断。
- 标 **（新增）** 的文件、函数、字段目前不存在，名称可在实现时调整；其余路径和符号已核对。
- Mailcraft 指 UCSLabs/mailcraft（`d00bb66`）与 ZIDAN44/mailcraft（`dceff9b`）。两者声明 MIT OR Apache-2.0；默认只借鉴做法，若移植代码须保留版权声明。

### 迁移编号

| 迁移（新增） | 批次 | 内容 |
|---|---|---|
| `0013_thread_rules_and_sender_auth.sql` | v0.2.2 | `messages` 增加回复标记、认证结论；维护任务表 |
| `0014_folder_sync_snapshot.sql` | v0.3.0 | `folders` 增加 STATUS 快照、modseq、完整性标记 |

每次迁移都要同步更新 `crates/rustyfox-storage/src/db/mod.rs` 的常量、`LATEST_SCHEMA_VERSION` 和升级分支，并补“从版本 12 升级”的测试。

---

## 1. v0.2.2：安全与一致性补丁

### A1 会话误并（M）

**问题**：`crates/rustyfox-storage/src/db/messages_search.rs` 的 `resolve_thread_id` 在最后一步，只要同账户、`norm_subject` 相同、相隔 30 天内就合并，不要求是回复。两封独立的“日报”会进同一会话。

**设计**

- `crates/rustyfox-core/src/threading.rs` 新增 `is_reply_subject`，与 `normalize_subject` 共用前缀解析。`[External]`、`[外部]` 不算回复前缀。
- 主题合并改为以下规则，ID 匹配（`In-Reply-To`、`References`）始终优先：
  - 当前邮件是回复或转发：并入日期不晚于它、且最近的同主题会话。
  - 当前邮件不是回复：只能收编日期晚于它、且尚无原始邮件的“孤立回复”会话。
  - 双方都不是回复：不合并。
- 保留现有 30 天窗口、100 封上限和账户隔离。
- 不额外建占位父节点。`parse_eml_bytes` 已用首个 `References` 生成 `thr_<id>`，多数“父邮件缺失”的情况能归到一起；先补测试，确有缺口再处理。

**数据与重算**

- `0013` 给 `messages` 增加 `subject_is_reply`，新增 `maintenance_tasks` 表记录任务名、状态、进度。
- 升级事务内只加列，**不做全库重算**。升级由任何打开数据库的进程触发，包括 CLI 和 stdio MCP，大归档下会长时间占锁。
- 新增 `rethread_account`：按账户读取轻量字段，在内存中计算，只把变化的行按 500–1,000 条一批提交。它必须忽略旧 `thread_id`。
- 桌面启动后在 `spawn_blocking` 中执行，持有该账户同步锁；中断后可重来，结果相同。
- 仅跑 `rebuild-index` **不能修复旧会话**：它按路径复用原行，`insert_message` 重新匹配时会命中自己或旧成员。因此要做两处修改：匹配时排除自身 ID；`rebuild_index`（`crates/rustyfox-storage/src/mbox.rs`）末尾对涉及的账户调用 `rethread_account`。

**接口**：无 IPC 或 MCP Schema 变化。重算后 `thread_id` 可能改变，完成时发出 `mailbox-updated`，前端按邮件 ID 恢复选中项。

**测试与验收**

- 单测：两封“日报”分开；“日报”与“回复：日报”合并；原始邮件晚到时能收编孤立回复；中英文及全角冒号前缀。
- 保持 `resolve_thread_id_enforces_30d_subject_window_and_thread_member_cap` 通过。
- proptest：在不触及 100 封上限时，同一组邮件以任意顺序写入，再经 `rethread_account`，分组一致。
- 一致性：重算结果与“删除 SQLite 后从 `.eml` 重建”的分组一致。只比较 `sync_state = full` 的邮件，比较分组而非 ID 字符串。
- 用 `scale_50k_bench.rs` 记录 5 万封的重算耗时，界面在此期间可正常操作。

### A2 MCP、CLI 与阅读窗格正文一致（M）

**问题**：MCP 优先取 `text_body`，阅读窗格在有 HTML 时显示 HTML。发件人可以让两部分内容不同。相同逻辑重复出现在三处：

- `crates/rustyfox-mcp-core/src/router/authz.rs` 的 `frame_untrusted_message`
- `crates/rustyfox-mcp-core/src/router/resources.rs` 的 `rustyfox://message/` 分支
- `crates/rustyfox-cli/src/main.rs` 的 `frame_untrusted_message_json`

**设计**

- 在 `rustyfox-core` 新增 `display_text(&MessageDetail)`，返回：展示正文、来源（`html` / `text`）、两部分是否明显不同、是否发现隐藏文字。
- 选择规则与 `prepareBodyHtmlWithRemoteImages` 一致：有净化后的 HTML 就用 HTML，否则用纯文本。
- HTML 转文字时按节点处理，解码实体，保留换行，剔除行内样式明确隐藏的内容（如 `display:none`、`visibility:hidden`、零字号）。不能复用现在的 `strip_html_tags`，它只删标签。
- 不承诺识别所有视觉隐藏手法，例如白底白字。文档和工具说明都要写明。
- 差异判断先去掉 URL、空白和标点再比较。营销邮件两部分常有小差异，这个字段只作提示，不拦截。
- `forward_email`（`tools_async.rs`）引用原文时也改用展示正文，否则审批窗口与用户所见仍会不一致。

**接口**

- `UntrustedMessageOutput` 与 CLI JSON 增加 `body_source`、`body_parts_differ`、`hidden_text_present`、可选 `alternative_text`。
- `alternative_text` 仅在两部分不同时返回，与正文一样放进不可信内容边界。
- 工具数量和输入参数不变。搜索索引与过滤规则仍使用 `text_body`，本批不改。

**测试与验收**

- 单测：两部分相反、只有 HTML、只有图片、隐藏段落、GB18030、空纯文本。
- 同一封邮件从 `get_message`、`get_thread`、`rustyfox://message/`、CLI 读到的正文来源一致。
- 共用一组样本，Vitest 验证阅读窗格与 Rust 选择相同的部分。
- 重放 `specs/app-gates/mcp-policy`。如输出字段变化导致基线更新，逐条审阅差异，不整体覆盖。

### A3 图片信任加上发件人认证（M）

**问题**：`ReadingPane.tsx` 的 `isSenderTrusted` 只比对 From 地址，伪造地址即可触发远程图片加载。

**设计**

- `crates/rustyfox-core` 新增 `auth_results.rs`，解析 RFC 8601 `Authentication-Results`，输出 `pass`、`fail`、`unverifiable`。
- `pass` 的条件：
  - 结果由本账户的收件服务器写入；且
  - DMARC 通过且域与 From 一致；或没有 DMARC 结论时，DKIM 通过且签名域等于 From 域或是其父域。
- SPF 单独通过不算。From 有多个地址、头部过长或无法解析时一律为 `unverifiable`。
- 同一服务器明确写出 DMARC 失败时为 `fail`。

**多跳与伪造头**

- 邮件自带的 `Authentication-Results` 可由发件人任意伪造，只认已知服务标识（authserv-id）。标识按 `imap_host` 对应的服务商维护，不从邮件内容推断。
- 从上往下找第一个匹配的头，且它必须处于本服务商的接收段内。遇到首个不属于本服务商的 `Received` 后停止。
- **不能简单规定“必须位于第一个 `Received` 之上”**，服务商可能先写认证头再写 `Received`。具体顺序以采样为准。
- `ARC-Authentication-Results`、`X-` 开头的自定义头不作为通过依据。
- mbox / eml 导入与 `LocalArchive` 没有可信的收件服务器，固定为 `unverifiable`。

**采样**（启用某家服务商的规则前完成）

- 账户：QQ、163、Gmail，条件允许再加 126 和阿里云。
- 每家至少覆盖：正常外部邮件、同服务商内部邮件、转发或邮件列表、携带伪造认证头的测试邮件。伪造测试只在自己的账户之间进行。
- 记录标识、头部顺序、是否清除外来同名头、IMAP 返回是否完整。
- 仓库只保存脱敏后的头部样本，不含真实地址、IP、Message-ID、主题。
- 没有可靠标识，或服务商不清除同名伪造头的，保持 `unverifiable`，不加入表中。采样不足不阻塞 v0.2.2 发布，只是该服务商暂不自动加载图片。

**存储与接口**

- `0013` 给 `messages` 增加 `sender_auth`，默认 `unverifiable`。它只是可重算的派生值：完整邮件从 `.eml` 重算，仅头部的邮件在 `parse_header_only_bytes` 时写入。
- 历史 `full` 邮件由 A1 的维护任务机制补算，不阻塞启动。
- `MessageHeader` 增加 `sender_auth`，同步更新 `bindings.ts` 和 `previewMock.ts`。该字段会出现在 MCP 输出中，属于新增字段。
- `trusted_remote_senders` 不变。`ReadingPane.tsx` 的单封、会话展开、打印三条路径都改为“地址已信任且认证为 `pass`”。
- `fail` 与 `unverifiable` 都不自动加载（决策 1），不提供按账户或全局放宽的开关。手动“加载本封图片”始终保留，只对当前这封有效，不改写认证结论。
- 已有的信任名单保留，不清空、不要求重新添加。补算完成前，历史邮件按 `unverifiable` 处理。

**界面**：只在现有头部区域增加一行说明，不新增卡片或图标徽章。`unverifiable` 用中性文案“无法验证发件人，图片未自动加载”，`fail` 用警示文案，两者不能混用。

**测试与验收**

- 单测：折行、注释、引号、大小写、多个结果头、伪造头置顶、签名域仿冒（`evil-example.com` 对 `example.com`）、超长输入。
- proptest：任意字节输入不 panic，且在没有可信标识时绝不返回 `pass`。
- Vitest：地址已信任时，单封、会话展开、打印三条路径只有 `pass` 会自动调用 `fetchRemoteImages`；另两种结论须手动点击后才调用。
- `rebuild-index` 前后完整邮件的结论一致。
- 已采样服务商的结论写入 `docs/`，未采样的明确标注，并有测试确认其结果为 `unverifiable`。

### A4 Outlook 提示修正（S）

**问题**：预设提示可使用应用密码。[微软说明](https://support.microsoft.com/en-us/office/f4202ebf-89c6-4a8a-bec3-3d60cf7deaef)称 Outlook.com 已停用基本认证，而 RustyFox 没有 OAuth。

**设计**

- 更新以下位置，中英文一致：
  - `crates/rustyfox-core/src/presets.rs` 的 `auth_hint`
  - `crates/rustyfox-proto/src/autoconfig.rs` 的 Microsoft 365 分支
  - `apps/rustyfox-desktop/src/i18n/zh-CN.ts`、`en-US.ts` 的 `preset.outlook.hint`
- 文案直说：“当前版本不支持 Microsoft 登录（OAuth2），Outlook.com / Hotmail 通常无法添加。”不再建议应用密码，也不预告时间。
- `ProviderPreset` 与自动发现结果增加 `requires_oauth`（新增），前端据此显示提示，不靠匹配域名。
- 预设保留用于识别，但排到列表末尾。个人域名在提交前提示；Microsoft 365 自定义域名仅提示、不阻止，因为租户策略可能不同。
- 连接失败时显示同一原因，不引导用户反复输入密码。

**测试与验收**

- 更新 `presets.rs`、`autoconfig.rs` 单测与 `i18n.test.tsx`；检索不到“Outlook 应用密码”类提示。
- 已添加的账户配置不受影响。

### v0.2.2 发布条件

- A1–A4 完成，第 5 节检查全部通过。
- 用 v0.2.1 的真实数据副本升级一次，核对邮件数、标签、未读数不变，只有会话分组变化。
- 升级前备份 `rustyfox.db`。旧版本能否打开升级后的库须实测，并写入发布说明。

---

## 2. v0.3.0：同步、告警、审批、附件

### B1 STATUS 跳过未变化的文件夹（M）

**现状**：`SyncMode::Full` 对每个文件夹执行 SELECT；没有时间窗口时拉取 `1:*` 的全部标志。

**设计**

- `crates/rustyfox-proto/src/sync.rs`：在 `LIST` 之后、首次 SELECT 之前，对 INBOX 以外的文件夹查询 `STATUS (MESSAGES UIDNEXT UIDVALIDITY UNSEEN)`；服务器支持 CONDSTORE 时加 `HIGHESTMODSEQ`。
- `async-imap 0.11.3` 已有 `Session::status`。需注意：服务器没有返回匹配的文件夹时，它会给出全默认值。因此任一必需字段缺失都视为“未知”，按原流程同步。
- 全部满足才跳过：
  - 快照字段相同，且上次已完整同步；
  - 没有待写回操作；
  - 账户同步策略没有变化；
  - 距上次全量核对不超过 6 小时；
  - 不是用户手动同步或指定文件夹同步。
- 保存的是**同步开始前**取得的 STATUS 值，且仅在该文件夹提交成功后写入。同步期间发生变化时，下次会重新同步，不会漏掉。

**漏检兜底**

- 没有 `HIGHESTMODSEQ` 时，星标变化或“一封变已读、另一封变未读”不会反映在计数中，由 6 小时全量核对和手动同步兜底。
- 默认每次每个文件夹最多下载 200 封，历史邮件靠后续同步逐步补齐。只要被截断或有部分失败，就不能标为完整，否则会永久停止补历史。
- 被跳过的文件夹仍须参与现有保留期清理。
- 某服务器对 STATUS 返回 BAD 时，本次会话停用该优化；网络错误走现有重连流程。

**数据**：`0014` 给 `folders` 增加 STATUS 快照、`highest_modseq`、`sync_complete`、`last_full_reconcile_at`、策略指纹。全部可丢弃，丢失后走一次全量。改名、清空、UIDVALIDITY 变化及 `rebuild-index` 后清除快照。

**测试与验收**

- 扩展 `sync.rs` 中 `spawn_multi_folder_server`：无变化、仅新增、仅删除、仅星标、删除与新增相抵、STATUS 缺字段、返回 BAD、同步中途变化。
- 覆盖被截断的文件夹，确认能继续补完历史。
- 20 个未变化文件夹、一次非手动同步：除 INBOX 外不发 SELECT 和 FETCH。
- 用真实账户记录优化前后的往返次数和耗时，写入 `docs/perf-baseline.md`。

### B2 CONDSTORE 增量标志（M，依赖 B1）

**设计**

- 服务器声明 CONDSTORE 或 QRESYNC 时使用 `select_condstore`。未返回有效 `highest_modseq` 则走原流程。
- 标志变化：`UID FETCH 1:* (UID FLAGS) (CHANGEDSINCE <modseq>)`。
- 新邮件：`<last_uid+1>:*`，继续过滤服务器重复返回的最大 UID。
- **CONDSTORE 不报告删除**：必须另用 `UID SEARCH` 核对本地 UID 范围。沿用现有保护：非空文件夹返回空集合时按错误处理，不删除本地邮件。
- modseq 取 SELECT 返回的值，不取 FETCH 中的最大值，且只在提交成功后保存。
- 出现以下任一情况，本次不推进 modseq：下载被截断、部分失败、因待写回操作跳过了某个 UID 的标志。
- UIDVALIDITY 变化、上次不完整或超过 6 小时未核对时走全量。
- 不做 QRESYNC 和 NOTIFY，待有真实数据证明 B1、B2 不够再评估。

**测试与验收**

- Mock IMAP：标志变化、删除、无 modseq、modseq 回退、待写回冲突、断线重连后结果正确。
- 对照测试：随机生成一串服务器变更，CONDSTORE 与全量路径的最终本地状态一致。
- 网易账户仍先完成 RFC 2971 ID；Gmail `auto_append_sent = false` 行为不变。

### B3 收信与发信告警（M–L，依赖 A3）

**收信**

- `crates/rustyfox-core` 新增 `sender_warnings.rs`，纯函数，不联网，输出结构化原因。
- 首批只做三类：
  - 服务器明确判定认证失败；
  - 发件域名与已知联系人域名只差一个字符或形近字符；
  - 链接文字写明一个网址，实际指向另一主机。
- 已知联系人取自 `contacts` 表和账户自身地址，不把“仅给我发过信的人”当作已知。
- 主机名过短不参与仿冒判断，避免误报。常见邮箱服务域名设排除表。
- 链接不一致**不显示横幅**，因为营销邮件普遍使用跟踪域名。悬停时在状态栏显示真实地址，点击时确认一次。
- `MessageHeaderMeta.tsx` 现有的显示名与 Reply-To 提示迁入同一模型，保持一行文字。
- 首版不做品牌名单和“疑似机器生成域名”。

**发信**

- 新增 IPC `check_outgoing_recipients`，由 `ComposeTab.tsx` 的 `handleSend` 在入队前调用。
- 检查两项：收件人疑似已知地址的仿冒；To/Cc 中至少 5 位外部收件人、分属至少 2 个域名且互相可见。
- 外部指不属于任何已配置账户的域名。用户全是公共邮箱账户时不做第二项。回复中原本已互相可见的人不重复提示。
- 使用现有 `ConfirmDialog.tsx`，选项为“返回修改”和“仍然发送”。检查本身失败时提示用户，但不丢草稿。

**接口**：`RenderedMessage` 增加 `warnings`。MCP `get_message` 可附带同样的数据；工具输入不变。

**测试与验收**

- Rust 单测：同形字符、punycode、子域名、短域名、中文显示名，以及合法的跟踪链接。
- Vitest：真实地址显示、点击确认、重复点击发送只入队一次。
- 用至少 200 封本人日常邮件在本地统计误报，只记录数量。仿冒域名误报超过 1% 时收紧规则后再发布。
- `check_ui_hygiene.py` 通过，中英文、浅深色下均可读。

### B4 MCP `ask` 审批（L，依赖 A2、B3）

**策略格式**

- `allow_send`、`allow_delete`、`allow_permanent_delete` 接受 `false`、`"ask"`、`true`，其余开关仍为布尔。默认全部 `false`。
- 旧文件无需迁移，`true` 保持原含义，升级时不改写用户文件。
- 设置页把这三项改为三档：关闭、每次询问、直接允许。从“关闭”开启时一律先到“每次询问”（决策 2）；选“直接允许”须再确认一次，三项分别设置。
- 不采用“`allow_send = true` 加另一个审批开关”的写法。旧版本会忽略新开关并直接发送；而读到 `"ask"` 会解析失败，进入现有 `McpPolicy::fail_closed()`，更安全。
- 修改 `policy.rs`、`McpTab.tsx`、`bindings.ts`、`previewMock.ts`；`mode_badge` 把 `ask` 视为可写。
- 移入废纸篓的 `move_message` 与 `delete_message` 使用同一档审批。永久删除沿用现有的双重检查：两个开关任一为 `false` 就拒绝，任一为 `"ask"` 就询问，且只询问一次。
- **不提供任何批准类 MCP 工具，审批窗口也不提供“始终允许”。** 长期权限只能在设置中修改。

**流程**

1. 按现有顺序完成权限、账户、收件人、域名检查并生成邮件。
2. 为 `ask` 时，对最终内容计算 SHA-256：账户、发件人、全部收件人、主题、两种正文、回复关系、附件内容。
3. 在 `McpContext` 中新增审批通道，桌面端注入实现。发出 `mcp-approval-requested` 事件，界面通过新增 IPC 读取和处理请求。
4. 批准时须带回请求 ID 和哈希。不匹配、已过期或已处理的请求一律拒绝。
5. 批准后重新读取策略、账户和限额，再次核对哈希，然后占用发送名额并入队。
6. 删除类操作的哈希绑定邮件 ID、`content_sha256`、当前文件夹及是否永久删除；执行前重新读取，变化则作废。

**超时与离线**

- stdio 代理对发送类等待 95 秒，对普通工具 30 秒；部分 MCP 客户端自身超时可能更短。审批默认 55 秒，只能在 `mcp_policy.toml` 中调整，范围 15–300 秒，超出范围按策略无效处理，全部拒绝。上线前用实际使用的客户端实测；若有客户端更早超时，下调默认值，不上调。
- `crates/rustyfox-mcp/src/main.rs` 的 `proxy_timeout_for_request` 须覆盖审批时长加原执行时长，并包括删除和移动。
- 客户端断开、取消或超时后请求立即失效，之后点击“允许”也不得发送。须验证 HTTP 会话断开能否传到处理函数；不能时以服务端超时为准。
- 桌面未运行、独立模式或窗口通道不可用时，`ask` 直接拒绝，返回 `approval_unavailable`，并建议改用 `create_draft`。不降级为放行。
- 桌面在代理连接后退出时，沿用“发送类不回退到独立模式”的现有行为。
- 等待期间不占用数据库连接、同步锁或 `spawn_blocking` 线程。删除类工具现在在 `spawn_blocking` 内执行，审批须提前到 `dispatch_tool_call_inner` 的异步部分。

**防打扰与审计**

- 同时最多 3 个待审批请求，超出直接拒绝；已有相同哈希的请求待审批时，后来的直接拒绝。一次批准只放行一个请求。
- 拒绝、超时、不可用均写入 `mcp_audit_log`，`allowed = 0`，不占发送名额。批准后的发送仍由 `reserve_mcp_send_slot` 控制滚动限额。
- 日志不记录正文和完整收件人，沿用摘要方式。

**界面**

- 显示账户、全部收件人、主题、正文、附件及 B3 的提示。所有内容按纯文本显示，不可见字符和方向控制符用可见标记代替。
- 默认焦点在“拒绝”，回车不触发“允许”，窗口出现后短暂禁用“允许”。
- 应用在托盘时发系统通知，不抢占焦点；点击通知后进入审批。

**测试与验收**

- Rust：批准、拒绝、超时、取消、重复批准、哈希不符、批准前策略改为拒绝、限额用尽、队列已满。
- 故障注入：在“批准后、入队前”中断，不发送；SMTP 已接受后保持现有“绝不报告为失败”的行为。
- 解析：`false`、`true`、`"ask"`、未知字符串；未知值必须全部拒绝。
- Vitest：键盘操作、长收件人列表、倒计时、控制字符；从“关闭”开启后写入 `"ask"`，未经二次确认不会写入 `true`；已有的 `true` 打开设置页后不变。
- `mcp-policy` 门禁新增“`ask` + 独立模式”，断言无 SMTP 效果、返回错误且审计为拒绝；原有三个用例语义不变。
- 工具仍为 19 个，资源仍为 3 个。同步更新 `AGENTS.md` 对策略格式的描述。

### B5 `winmail.dat`（M）

**设计**

- `crates/rustyfox-core` 新增 `tnef.rs`，按公开的 [MS-OXTNEF] 规范读取附件文件。
- 识别条件：MIME 类型为 `application/ms-tnef`、`application/vnd.ms-tnef`，或文件名为 `winmail.dat`；并且内容签名正确。
- 只提取文件名、大小、数据。不解析富文本正文、OLE 对象，也不展开内嵌邮件；遇到时列为“未能展开”。
- **不改动现有附件编号**：`AttachmentMeta.part_index` 仍对应 `.eml` 中的顶层附件。内层文件按需列出，不写 SQLite、不落缓存。

**安全上限**（首版值，按样本调整）

- 输入不超过 64 MiB，最多 256 个文件，内层数据总量不超过输入大小。
- 属性数量、文件名长度设上限；所有长度先检查再分配；递归深度为 0。
- 校验和错误或截断时保留已确认完整的文件，并提示“部分内容无法读取”。原始 `winmail.dat` 始终可另存。
- 文件名经过 `sanitize_windows_filename`；保存走 `write_attachment_safely` 并带网络来源标记；打开前经过 `is_blocked_executable_attachment`。

**接口**

- 新增 IPC：列出内层文件、保存内层文件；预览复用 `AttachmentPreviewModal.tsx`。
- 附件未缓存时先走 `resolve_attachment_bytes`。
- 首版不增加 MCP 工具，也不把内层文件名加入搜索，避免索引依赖按需解析的结果。

**测试与验收**

- 自制合成样本：单文件、多文件、中文名、重名、截断、错误校验和、超大长度、内嵌邮件。不提交真实邮件。
- proptest：任意输入不 panic，输出总量不超过上限。
- 用至少 3 个 Outlook 实际生成的样本人工核对，提取文件的哈希与原文件一致。
- 伪装为 `.pdf.exe` 的内层文件不能直接打开。

### v0.3.0 发布条件

- B1–B5 完成；若 B4 延期，可先发布其余各项，但不得上线只有界面、没有后端校验的 `ask`。
- 至少用 QQ、163、Gmail 各完成一轮收信、标志、删除、断网、恢复。
- 两个行为门禁通过，ARM64 与 x64 构建均通过 PE 检查。

---

## 3. v0.3.x：独立小批次

共三项，按 C1、C2、C3 的顺序做，完成一项发布一项。

### C1 解析器健壮性测试（M，依赖 A3、B5）

**现状**：`eml.rs`、`html.rs`、`mime.rs`、`search.rs`、`remote_img.rs`、`eml_store.rs`、`mbox.rs` 已有 proptest，但多以短随机字节为主，很难走到深层分支；BODYSTRUCTURE 没有属性测试。

**设计**

- 沿用现有 `proptest` 和稳定版工具链，不引入新的模糊测试框架，不新增独立工作区。
- 分三层：
  - **畸形语料回归**：各 crate 的 `tests/corpus/`（新增）存放小型合成样本，每个样本写明预期结果。
  - **结构化生成**：先生成合法邮件，再做截断、改长度、重复边界、深层嵌套、混入非法字符等变形。
  - **定时加深**：同一批属性测试增加用例数。
- 目标：`parse_eml_bytes`、`parse_header_only_bytes`、`sanitize_email_html`、`parse_bodystructure`、mbox 导入，以及新增的认证头和 TNEF 解析。C3 完成时补上 `.ics`。
- 除“不 panic”外，还要检查：输出不超过上限；净化后没有脚本和事件属性；相同输入得到相同结果；没有可信标识时不返回 `pass`。
- `parse_bodystructure` 的参数是已解析的结构，测试须从原始 IMAP 响应经 `imap-proto` 解析后再进入，才能覆盖真实路径。

**运行方式**

- 日常用例随现有 `cargo nextest` 在 ARM64 与 x64 两个 CI 任务中运行，属于 PR 必过项，新增耗时控制在 2 分钟内。
- 新增 `.github/workflows/robustness.yml`：`windows-latest`、x64、每周一次加手动触发，用 `PROPTEST_CASES` 放大用例数，总时长不超过 45 分钟，不作为 PR 必过项。Action 固定到提交哈希。
- `mbox.rs` 现有测试写死 32 例，不受该环境变量影响，须改为日常 32 例、定时任务可放大。
- 新增 `.config/nextest.toml`，为单个测试设超时，用来发现死循环；nextest 按进程隔离，栈溢出不会带垮其他测试。
- 进程直接崩溃时 proptest 来不及保存输入。定时任务须先把当前输入写入临时目录，失败时作为构建产物上传。
- 失败输入缩小后转成语料回归样本。语料只用合成数据，单个不超过 64 KiB；大尺寸用例在测试中生成。

**局限**：没有覆盖率引导，发现深层问题的能力弱于专门的模糊测试。靠结构化生成和持续积累语料弥补，不宣称等效。

**验收**

- 上述每个目标至少有一项结构化属性测试和 5 个畸形样本。
- 在临时分支分别注入 panic 和死循环，确认测试失败，且能取得可复现的输入。
- ARM64、x64 日常测试通过，定时任务手动跑通一次。
- 发布构建的依赖和产物不变。

### C2 统一命令表与自定义快捷键（M）

- 新增 `apps/rustyfox-desktop/src/commands/`，集中定义命令 ID、i18n 标签、可用条件、各方案的默认按键。
- 第一步只重构：`useShortcuts.ts`、`CommandPalette.tsx`、快捷键说明和菜单共用命令表，行为不变。先为现有三种方案补快照测试。
- 第二步开放自定义，经 `useSettings.ts` 保存；检测冲突并可恢复默认。
- 删除、永久删除、发送不能绑定为无修饰键的单键。中文输入法组字期间不触发快捷键。
- 这是前端命令表，**不自动暴露给 MCP**。
- 验收：原有快捷键测试无需改预期即可通过；面板显示的按键与实际一致。

### C3 `.ics` 只读卡片（M）

- `crates/rustyfox-core` 新增 `ical.rs`，只读取首个 `VEVENT` 的主题、时间、地点、组织者、状态、重复规则和 `METHOD`。
- 覆盖 `text/calendar` 正文部分与 `.ics` 附件。需先用样本确认 `mail-parser` 如何归类前者，仅头部的邮件按需下载。
- 时区：支持 UTC、IANA 名称、常见 Windows 时区名。无法识别时原样显示时间和时区名，**不猜测换算**。
- 重复规则只作文字说明，不展开日程。不自动回复、不发送接受或拒绝，不写入日历。
- 外观为正文上方的单层细线区块，提供“另存 .ics”。地点按纯文本处理。
- 上限：1 MiB、单行和属性数量受限。
- 验收：Outlook、Gmail、飞书或腾讯会议样本时间正确；覆盖取消、全天、跨时区、夏令时与畸形输入。

---

## 4. 已定决策

以下四项已定案，执行时不再逐项确认。要改变结论，先改本节，再改代码。

| # | 问题 | 结论 | 约束的条目 |
|---|---|---|---|
| 1 | 已信任的发件人无法验证时，是否自动加载图片 | **不自动加载**，逐封手动加载 | A3 |
| 2 | 在界面开启 MCP 发送或删除时，默认哪一档 | **默认 `ask`**，“直接允许”须另行确认 | B4 |
| 3 | 是否恢复仅微软 OAuth（原 C5） | **不做**，从路线中移除 | A4、v0.3.x |
| 4 | 是否做稍后提醒（原 C4） | **不做**，从路线中移除 | v0.3.x |

### 决策 1：无法验证时不自动加载图片

- **理由**：From 地址可以伪造。无法验证时仍自动加载，原来的漏洞就还在。误拦只多一次点击，误放则会向发件人暴露已读状态和 IP。
- **约束**：只有“地址已信任且结论为 `pass`”才自动加载；不提供放宽开关；手动加载始终可用。
- **接受的代价**：导入的归档邮件，以及不提供可靠认证结果的服务商，每封都要手动加载。

### 决策 2：MCP 开启后默认逐次审批

- **理由**：邮件内容可能诱导 Agent 发信或删信，而这两类操作难以撤回。逐次审批保留了功能，也让用户看到最终内容。
- **约束**：
  - 出厂默认仍全部为 `false`，`ask` 只是用户主动开启后的第一档。
  - 已有的 `true` 不改动，无人值守的自动化不受影响。
  - 审批默认 55 秒；桌面未运行时拒绝，不放行。
  - `ask` 的后端校验与三档界面同一版本发布。B4 未完成前，设置页保持现有开关。

### 决策 3：不做微软 OAuth

- **理由**：此前已决定不做 OAuth2，目前没有新的需求依据。它还需要长期维护应用注册、令牌刷新和租户兼容，而且没有真实账户可供验证的记录。
- **约束**：A4 照做，文案不预告支持时间；不预留登录入口、令牌字段或空实现。`requires_oauth` 只用于显示提示。
- **接受的代价**：Outlook.com / Hotmail 仍无法使用。

### 决策 4：不做稍后提醒

- **理由**：提醒时间不在 `.eml` 中，删除 SQLite 后无法重建。为此另建一份备份文件，会在“`.eml` 为唯一数据源”之外多出一套需要维护一致性的状态，而且无法跨设备同步，收益不足。
- **约束**：不新增提醒表、备份文件或服务器文件夹。星标和标签的现有行为不变。

## 5. 每项改动的检查

```powershell
.\scripts\cargo-arm64.ps1 clippy --workspace --all-targets --target aarch64-pc-windows-msvc '--' -D warnings
.\scripts\cargo-arm64.ps1 test --workspace --target aarch64-pc-windows-msvc
.\scripts\cargo-arm64.ps1 clippy --manifest-path apps/rustyfox-desktop/src-tauri/Cargo.toml --all-targets --target aarch64-pc-windows-msvc '--' -D warnings
.\scripts\cargo-arm64.ps1 test --manifest-path apps/rustyfox-desktop/src-tauri/Cargo.toml --target aarch64-pc-windows-msvc
Set-Location apps\rustyfox-desktop; npm run build; npm test
Set-Location ..\..; uv run python scripts/check_ui_hygiene.py
```

涉及 MCP、发信或正文输出时，先构建 release 版 CLI 与 MCP，再执行：

```powershell
rust-anything app replay specs/app-gates/mail-send --build target/aarch64-pc-windows-msvc/release/rustyfox-cli.exe
rust-anything app replay specs/app-gates/mcp-policy --build target/aarch64-pc-windows-msvc/release/rustyfox-mcp.exe
```

- PowerShell 5.1 中逐条检查 `$LASTEXITCODE`，不能只看最后一条命令。
- x64 由现有 CI 的 `verify-x64` 覆盖；`bindings.ts` 不得有未提交的生成差异。
- 改动搜索解析或索引时，须同时覆盖 trigram 与 1–2 字 LIKE 两条路径。本计划不改变搜索语法。
- 界面改动检查浅色、深色、中文、英文，以及 960×600 和 1280×800。
- 新依赖须通过 `cargo deny`，不得引入 OpenSSL；能用现有依赖解决的不新增。

## 6. 建议的提交顺序

1. A4：文案，可立即合入
2. A1：规则与测试 → 迁移 → 重算
3. A2：公共函数 → 三处调用 → 门禁
4. A3：采样 → 解析 → 存储 → 界面 → **发布 v0.2.2**
5. B1 → B2：每步单独合入，保留全量路径
6. B5：可与同步并行
7. B3：收信 → 发信
8. B4：策略解析 → 审批通道 → 界面 → 门禁 → **发布 v0.3.0**
9. C1：语料与属性测试 → nextest 超时 → 定时任务
10. C2：重构 → 自定义快捷键
11. C3：解析 → 卡片，并把 `.ics` 加入 C1 的测试目标

## 7. 主要风险

| 风险 | 应对 |
|---|---|
| 会话重算改变用户熟悉的分组 | 只改主题合并规则；发布说明写明；升级前备份数据库 |
| 服务商认证头不可靠 | 未采样即 `unverifiable`，不猜测标识 |
| 同步优化漏掉删除或星标 | 6 小时全量核对、手动同步不跳过、与全量路径对照测试 |
| 客户端超时后又点了允许 | 请求即时失效，批准时核对 ID、哈希和有效期 |
| 告警过多导致被忽视 | 首批只做高把握规则，发布前统计误报 |
| 新解析器处理恶意附件 | 先设上限再分配；proptest 与畸形语料在 ARM64、x64 上都运行 |
| 随机测试漏掉深层问题 | 结构化生成、每周加深运行，失败样本转为固定回归 |
| 无法验证的邮件多，图片需频繁手动加载 | 用中性文案说明原因；优先补齐常用服务商的采样，不放宽规则 |
| `ReadingPane.tsx`、`sync.rs` 已较大 | 新逻辑放独立模块，不顺带大规模重构 |

## 8. 参考

- [UCSLabs/mailcraft](https://github.com/UCSLabs/mailcraft)、[ZIDAN44/mailcraft](https://github.com/ZIDAN44/mailcraft)
- [RFC 8601：Authentication-Results](https://www.rfc-editor.org/rfc/rfc8601)
- [RFC 7162：CONDSTORE / QRESYNC](https://www.rfc-editor.org/rfc/rfc7162)
- [MS-OXTNEF](https://learn.microsoft.com/openspecs/exchange_server_protocols/ms-oxtnef/)
- [微软：Outlook.com 停用基本认证](https://support.microsoft.com/en-us/office/f4202ebf-89c6-4a8a-bec3-3d60cf7deaef)

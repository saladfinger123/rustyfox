import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, it } from "vitest";
import { McpTab } from "../components/McpTab";
import type { McpSettingsSnapshot, SkillTargetStatus } from "../types";

function makeSnapshot(): McpSettingsSnapshot {
  return {
    policy: {
      server: { http_enabled: true, http_bind: "127.0.0.1:47291", require_bearer_token: true },
      permissions: {
        allow_read: true,
        hide_auth_messages: true,
        allow_draft: false,
        allow_attachment_write: false,
        allow_mark_read_flag: false,
        allow_move_archive_label: false,
        allow_delete: false,
        allow_permanent_delete: false,
        allow_send: false,
      },
      limits: {
        max_sends_per_hour: 20,
        max_attachment_read_mb: 10,
        max_recipients_per_send: 20,
        approval_timeout_secs: 55,
        allowed_accounts: [],
        allowed_recipient_domains: [],
      },
    },
    bearer_token: "rfx_test_1234567890abcdef1234567890",
    token_warning: null,
    endpoint: "127.0.0.1:47291",
    running: true,
    mode_badge: "RO",
    policy_path: "C:\\demo\\mcp_policy.toml",
    stdio_config_json: "{\"mcpServers\":{\"rustyfox\":{\"command\":\"rustyfox-mcp.exe\",\"args\":[]}}}",
    mcp_client_configs: [
      {
        id: "claude_code",
        label_en: "Claude Code",
        label_zh: "Claude Code",
        target_file: "~/.claude.json (project: .mcp.json)",
        target_file_zh: "~/.claude.json（项目级：.mcp.json）",
        format: "json",
        snippet: "{\"mcpServers\":{\"rustyfox\":{\"command\":\"rustyfox-mcp.exe\",\"args\":[]}}}",
        doc_url: "https://code.claude.com/docs/en/mcp",
      },
      {
        id: "gemini_cli",
        label_en: "Gemini CLI",
        label_zh: "Gemini CLI",
        target_file: "~/.gemini/settings.json (project: .gemini/settings.json)",
        target_file_zh: "~/.gemini/settings.json（项目级：.gemini/settings.json）",
        format: "json",
        snippet: "{\"mcpServers\":{\"rustyfox\":{\"command\":\"rustyfox-mcp.exe\",\"args\":[]}}}",
        doc_url: "https://geminicli.com/docs/tools/mcp-server/",
      },
      {
        id: "windsurf",
        label_en: "Windsurf / Devin",
        label_zh: "Windsurf / Devin",
        target_file: "~/.config/devin/mcp_config.json (older Windsurf Cascade: see client documentation)",
        target_file_zh: "~/.config/devin/mcp_config.json（旧版 Windsurf Cascade 请见该客户端文档）",
        format: "json",
        snippet: "{\"mcpServers\":{\"rustyfox\":{\"command\":\"rustyfox-mcp.exe\",\"args\":[]}}}",
        doc_url: "https://docs.windsurf.com/windsurf/cascade/mcp",
      },
      {
        id: "codex",
        label_en: "OpenAI Codex",
        label_zh: "OpenAI Codex",
        target_file: "~/.codex/config.toml (project: .codex/config.toml)",
        target_file_zh: "~/.codex/config.toml（项目级：.codex/config.toml）",
        format: "toml",
        snippet: "[mcp_servers.rustyfox]\ncommand = \"rustyfox-mcp.exe\"\nargs = []\n",
        doc_url: "https://developers.openai.com/codex/mcp",
      },
    ],
  };
}

function makeTargets(): SkillTargetStatus[] {
  return [
    {
      target_id: "shared_agents",
      title_en: "Shared Agent Skills Standard",
      title_zh: "通用 Agent Skills 标准目录",
      display_dir: "~/.agents/skills/rustyfox/",
      resolved_path: "C:\\Temp\\home\\.agents\\skills\\rustyfox",
      doc_url: "https://developers.openai.com/codex/skills",
      verified_date: "2026-12-31",
      detected: true,
      detected_agents: ["Codex", "Cursor"],
      covered_agents: ["Codex", "Gemini CLI", "Cursor", "OpenCode", "Goose", "Pi"],
      state: "not_installed",
      installed_version: null,
      bundled_version: "0.4.0",
    },
    {
      target_id: "claude_code",
      title_en: "Claude Code",
      title_zh: "Claude Code",
      display_dir: "~/.claude/skills/rustyfox/",
      resolved_path: "C:\\Temp\\home\\.claude\\skills\\rustyfox",
      doc_url: "https://code.claude.com/docs/en/skills",
      verified_date: "2026-12-31",
      detected: true,
      detected_agents: ["Claude Code"],
      covered_agents: ["Claude Code"],
      state: "user_modified",
      installed_version: "0.4.0",
      bundled_version: "0.4.0",
    },
    {
      target_id: "windsurf",
      title_en: "Windsurf (Cascade)",
      title_zh: "Windsurf (Cascade)",
      display_dir: "~/.codeium/windsurf/skills/rustyfox/",
      resolved_path: "C:\\Temp\\home\\.codeium\\windsurf\\skills\\rustyfox",
      doc_url: "https://docs.windsurf.com/windsurf/cascade/skills",
      verified_date: "2026-12-31",
      detected: false,
      detected_agents: [],
      covered_agents: ["Windsurf"],
      state: "not_installed",
      installed_version: null,
      bundled_version: "0.4.0",
    },
  ];
}

describe("C5 Multi-agent Skill Installer & MCP Client Config Snippets", () => {
  afterEach(() => {
    cleanup();
    clearMocks();
  });

  it("sorts detected targets first, collapses undetected targets, installs selected, confirms conflict overwrite, uninstalls, and switches MCP config format", async () => {
    const installCalls: Array<{ targetIds: string[]; force: boolean }> = [];
    const uninstallCalls: string[] = [];
    const exportCalls: Array<{ destDir: string; force: boolean }> = [];

    mockIPC((cmd, args) => {
      if (cmd === "get_mcp_settings") return makeSnapshot();
      if (cmd === "list_mcp_audit_log") return [];
      if (cmd === "list_skill_targets") return makeTargets();
      if (cmd === "install_skill_targets") {
        const a = args as { targetIds: string[]; force: boolean };
        installCalls.push(a);
        return a.targetIds.map((id) => ({
          target_id: id,
          installed_path: `C:\\Temp\\${id}\\SKILL.md`,
          state: "up_to_date",
          skipped_conflict: false,
        }));
      }
      if (cmd === "uninstall_skill_target") {
        const a = args as { targetId: string };
        uninstallCalls.push(a.targetId);
        return true;
      }
      if (cmd === "pick_dialog_path") return "C:\\Temp\\exported-skills";
      if (cmd === "export_skill_to_dir") {
        const a = args as { destDir: string; force: boolean };
        exportCalls.push(a);
        return `${a.destDir}\\rustyfox\\SKILL.md`;
      }
      return null;
    });

    render(<McpTab onPolicySaved={() => {}} />);

    // Detected targets render immediately; undetected Windsurf is collapsed initially
    await waitFor(() => {
      expect(screen.getByText("~/.agents/skills/rustyfox/")).toBeTruthy();
      expect(screen.getByText("~/.claude/skills/rustyfox/")).toBeTruthy();
    });
    expect(screen.queryByText("~/.codeium/windsurf/skills/rustyfox/")).toBeNull();

    // Expanding undetected group reveals Windsurf
    fireEvent.click(screen.getByRole("button", { name: /未检测到|undetected/i }));
    expect(screen.getByText("~/.codeium/windsurf/skills/rustyfox/")).toBeTruthy();

    // Clicking batch install invokes install_skill_targets with force=false
    fireEvent.click(screen.getByRole("button", { name: /安装所选|Install Selected/i }));
    await waitFor(() => {
      expect(installCalls.length).toBe(1);
    });
    expect(installCalls[0].force).toBe(false);
    expect(installCalls[0].targetIds).toContain("shared_agents");

    // Clicking Overwrite on user_modified Claude Code opens confirmation dialog; confirming passes force=true
    fireEvent.click(screen.getByRole("button", { name: /覆盖为最新版|Overwrite with Latest/i }));
    const confirmBtn = await screen.findByRole("button", { name: /确认覆盖|Overwrite$/i });
    fireEvent.click(confirmBtn);
    await waitFor(() => {
      expect(installCalls.some((c) => c.force === true && c.targetIds.includes("claude_code"))).toBe(true);
    });

    // Uninstall calls uninstall_skill_target for claude_code
    fireEvent.click(screen.getByRole("button", { name: /卸载|Uninstall/i }));
    await waitFor(() => {
      expect(uninstallCalls).toContain("claude_code");
    });

    // Export to folder picks dir and calls export_skill_to_dir
    fireEvent.click(screen.getByRole("button", { name: /导出 Skill 到文件夹|Export Skill to Folder/i }));
    await waitFor(() => {
      expect(exportCalls).toEqual([{ destDir: "C:\\Temp\\exported-skills", force: false }]);
    });

    // Client MCP config selector shows each client's own config path and switches cleanly
    expect(screen.getByText(/~\/\.claude\.json/)).toBeTruthy();
    const select = screen.getByRole("combobox");
    fireEvent.change(select, { target: { value: "gemini_cli" } });
    expect(screen.getByText(/~\/\.gemini\/settings\.json/)).toBeTruthy();
    fireEvent.change(select, { target: { value: "windsurf" } });
    expect(screen.getByText(/~\/\.config\/devin\/mcp_config\.json/)).toBeTruthy();
    fireEvent.change(select, { target: { value: "codex" } });
    expect(screen.getByText(/~\/\.codex\/config\.toml/)).toBeTruthy();
    expect(screen.getByText(/\[mcp_servers\.rustyfox\]/)).toBeTruthy();
  });

  it("renders dual-data-dir conflict warning card, shows Claude+shared overlap note, and avoids auto-checking Windsurf when shared_agents is detected", async () => {
    const snap = makeSnapshot();
    snap.data_dir_conflict = {
      active_path: "C:\\Users\\demo\\AppData\\Local\\dev.rustyfox.mail",
      alternate_path: "C:\\Users\\demo\\AppData\\Local\\RustyFox",
      persisted: true,
      active_messages: 42,
      active_accounts: 2,
      alternate_messages: 318,
      alternate_accounts: 1,
    };
    const targets = makeTargets().map((item) =>
      item.target_id === "windsurf"
        ? { ...item, detected: true, detected_agents: ["Windsurf"], state: "not_installed" as const }
        : item,
    );

    mockIPC((cmd) => {
      if (cmd === "get_mcp_settings") return snap;
      if (cmd === "list_mcp_audit_log") return [];
      if (cmd === "list_skill_targets") return targets;
      return null;
    });

    render(<McpTab onPolicySaved={() => {}} />);

    const conflictCard = await screen.findByTestId("data-dir-conflict-card");
    expect(conflictCard.textContent).toContain("dev.rustyfox.mail");
    expect(conflictCard.textContent).toContain("RustyFox");
    expect(conflictCard.textContent).toContain("42");
    expect(conflictCard.textContent).toContain("318");

    // Overlap note is shown because both shared_agents and claude_code are active
    const overlapNote = screen.getByTestId("skills-overlap-note");
    expect(overlapNote.textContent).toContain("~/.agents/skills/");
    expect(overlapNote.textContent).toContain("~/.claude/skills/");

    // Windsurf checkbox must NOT be pre-checked when shared_agents is already detected
    const windsurfLabel = screen.getByText("~/.codeium/windsurf/skills/rustyfox/").closest("label");
    const windsurfCheckbox = windsurfLabel?.querySelector("input[type='checkbox']") as HTMLInputElement;
    expect(windsurfCheckbox.checked).toBe(false);
  });
});

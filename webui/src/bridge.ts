import {
  DEFAULT_CONFIG,
  OFFLINE_STATUS,
  type AiSListUpdateResponse,
  type DnsCheckResponse,
  type ExecResult,
  type LoopMode,
  type PresetMode,
  type RulesUpdateResponse,
  type AiArtistsUpdateResponse,
  type StatusResponse,
  type StealthVerifyResponse,
  type ThemeMode,
  type DepurateConfig
} from "./types";

const MODULE_DIR = "/data/adb/modules/depurate";
const CTL_BIN = `${MODULE_DIR}/bin/depurate-ctl`;
const NEW_ISSUE_URL = "https://github.com/RabehX/Depurate/issues/new";
const EXEC_TIMEOUT_MS = 20000;
const REPORT_TIMEOUT_MS = 60000;

declare global {
  interface Window {
    ksu?: {
      exec: (cmd: string, options: string, callback: string) => void;
    };
    [key: string]: unknown;
  }
}

let callbackSeq = 0;

export function isMockMode(): boolean {
  if (typeof window === "undefined") return false;
  return new URLSearchParams(window.location.search).get("mock") === "1";
}

export function hasKsuBridge(): boolean {
  return typeof window !== "undefined" && typeof window.ksu?.exec === "function";
}

export function shQuote(value: string): string {
  return `'${value.replace(/'/g, "'\\''")}'`;
}

function toBase64Utf8(text: string): string {
  const bytes = new TextEncoder().encode(text);
  let binary = "";
  for (let i = 0; i < bytes.length; i += 1) {
    binary += String.fromCharCode(bytes[i]);
  }
  return btoa(binary);
}

function execKsu(cmd: string, timeoutMs = EXEC_TIMEOUT_MS): Promise<ExecResult> {
  return new Promise((resolve, reject) => {
    if (!hasKsuBridge()) {
      reject(new Error("KernelSU bridge unavailable"));
      return;
    }
    const cbName = `depurate_cb_${Date.now().toString(36)}_${callbackSeq++}`;
    let settled = false;

    const timer = window.setTimeout(() => {
      if (settled) return;
      settled = true;
      delete window[cbName];
      reject(new Error("Command timed out"));
    }, timeoutMs);

    window[cbName] = (errno: number, stdout?: string, stderr?: string) => {
      if (settled) return;
      settled = true;
      window.clearTimeout(timer);
      delete window[cbName];
      resolve({
        errno: Number(errno) || 0,
        stdout: stdout || "",
        stderr: stderr || ""
      });
    };

    try {
      window.ksu!.exec(cmd, "{}", cbName);
    } catch (err) {
      if (!settled) {
        settled = true;
        window.clearTimeout(timer);
        delete window[cbName];
        reject(err instanceof Error ? err : new Error(String(err)));
      }
    }
  });
}

const ctlCommand = (args: string[]) => [CTL_BIN, ...args.map(shQuote)].join(" ");

async function runShell(cmd: string, timeoutMs?: number): Promise<string> {
  const res = await execKsu(cmd, timeoutMs);
  if (res.errno !== 0) {
    const detail = (res.stderr || res.stdout || `exit ${res.errno}`).trim();
    throw new Error(detail);
  }
  return res.stdout;
}

const runCtl = (args: string[]): Promise<string> => runShell(ctlCommand(args));

/** The names are those of the fields in .github/ISSUE_TEMPLATE/bug_report.yml. */
const issueUrl = (version: string, phone: string) =>
  `${NEW_ISSUE_URL}?${new URLSearchParams({ template: "bug_report.yml", version, phone })}`;

export interface AppState {
  status: StatusResponse;
  config: DepurateConfig;
}

/** A change to save. Several can go to the daemon in one root command. */
export type Change =
  | { type: "set"; path: string; value: unknown }
  | { type: "mode"; mode: PresetMode }
  | { type: "pause" | "resume" | "theme-apply" | "theme-clear" };

function changeArgs(change: Change): string[] {
  switch (change.type) {
    case "set":
      return ["config", "set", change.path, JSON.stringify(change.value)];
    case "mode":
      return ["mode", change.mode];
    case "theme-apply":
      return ["theme", "apply"];
    case "theme-clear":
      return ["theme", "clear"];
    default:
      return [change.type];
  }
}

const STATE_SEPARATOR = "@@depurate@@";

// Every exec starts a new root shell, which costs more than the command itself, so changes and
// the state that follows them share one. `&&` stops at the first failure and reports it.
async function execState(changes: Change[]): Promise<AppState> {
  const out = await runShell(
    [
      ...changes.map((change) => `${ctlCommand(changeArgs(change))} >/dev/null`),
      ctlCommand(["status", "--json"]),
      `echo ${STATE_SEPARATOR}`,
      ctlCommand(["config", "get"])
    ].join(" && ")
  );
  const [status, config] = out.split(STATE_SEPARATOR);
  return {
    status: mergeStatus(JSON.parse(status) as Partial<StatusResponse>),
    config: mergeConfig(JSON.parse(config) as Partial<DepurateConfig>)
  };
}

const SECRET_KEYS = ["listenbrainz_token", "lastfm_api_key", "lastfm_api_secret", "lastfm_session_key"] as const;

function deepClone<T>(val: T): T {
  return JSON.parse(JSON.stringify(val)) as T;
}

function mergeConfig(raw: Partial<DepurateConfig> | null | undefined): DepurateConfig {
  const base = deepClone(DEFAULT_CONFIG);
  if (!raw || typeof raw !== "object") return base;
  return {
    ...base,
    ...raw,
    targets: { ...base.targets, ...(raw.targets || {}) },
    playback: { ...base.playback, ...(raw.playback || {}) },
    feed: { ...base.feed, ...(raw.feed || {}) },
    integrations: { ...base.integrations, ...(raw.integrations || {}) },
    privacy: { ...base.privacy, ...(raw.privacy || {}) },
    theme: { ...base.theme, ...(raw.theme || {}) },
    stealth: { ...base.stealth, ...(raw.stealth || {}) },
    ui: { ...base.ui, ...(raw.ui || {}) }
  };
}

function mergeStatus(raw: Partial<StatusResponse> | null | undefined): StatusResponse {
  const base = deepClone(OFFLINE_STATUS);
  if (!raw || typeof raw !== "object") return base;
  return {
    ...base,
    ...raw,
    targets: Array.isArray(raw.targets) && raw.targets.length > 0 ? raw.targets : base.targets,
    stats: { ...base.stats, ...(raw.stats || {}) },
    sleep_timer: { ...base.sleep_timer, ...(raw.sleep_timer || {}) },
    ab_loop: { ...base.ab_loop, ...(raw.ab_loop || {}) }
  };
}

function setByDotPath(target: Record<string, unknown>, dotPath: string, value: unknown): void {
  const parts = dotPath.split(".");
  let cursor: Record<string, unknown> = target;
  for (let i = 0; i < parts.length - 1; i += 1) {
    const key = parts[i];
    if (typeof cursor[key] !== "object" || cursor[key] === null) {
      cursor[key] = {};
    }
    cursor = cursor[key] as Record<string, unknown>;
  }
  cursor[parts[parts.length - 1]] = value;
}

/** Shows a change right away, before the daemon confirms it. */
export function previewChange(state: AppState, change: Change): AppState {
  if (change.type === "mode") return { ...state, status: { ...state.status, mode: change.mode } };
  if (change.type === "pause" || change.type === "resume") {
    const paused = change.type === "pause";
    return { ...state, status: { ...state.status, paused, state: paused ? "paused" : "active" } };
  }
  if (change.type !== "set") return state;
  const config = deepClone(state.config);
  setByDotPath(config as unknown as Record<string, unknown>, change.path, change.value);
  // Same rule as Config::normalize in the core.
  const { playback } = config;
  if (playback.max_video_height > 0 && playback.min_video_height > playback.max_video_height) {
    playback.min_video_height = playback.max_video_height;
  }
  return { ...state, config };
}

// Stateful in-memory preview backend used strictly when ?mock=1 is present in the URL.
interface MockStore {
  config: DepurateConfig;
  paused: boolean;
  appliedTheme: ThemeMode;
  sleepUntilMs: number;
  abLoop: { active: boolean; mode: LoopMode; a_ms: number; b_ms: number };
  rulesVersion: number;
  aiListEntries: number;
  aiArtistsEntries: number;
  dailyVideosToday: number;
  shortsRewritten: number;
  aiChannelsFiltered: number;
  titlesRestored: number;
  usernamesResolved: number;
}

let mockStore: MockStore | null = null;

function getMockStore(): MockStore {
  if (!mockStore) {
    mockStore = {
      config: deepClone(DEFAULT_CONFIG),
      paused: false,
      appliedTheme: "stock",
      sleepUntilMs: 0,
      abLoop: { active: false, mode: "off", a_ms: 0, b_ms: 0 },
      rulesVersion: 1,
      aiListEntries: 89365,
      aiArtistsEntries: 1420,
      dailyVideosToday: 4,
      shortsRewritten: 3,
      aiChannelsFiltered: 2,
      titlesRestored: 5,
      usernamesResolved: 7
    };
  }
  return mockStore;
}

function mockStatus(): StatusResponse {
  const store = getMockStore();
  const now = Date.now();
  const remainingS = store.sleepUntilMs > now ? Math.ceil((store.sleepUntilMs - now) / 1000) : 0;
  if (remainingS === 0 && store.sleepUntilMs > 0) {
    store.sleepUntilMs = 0;
  }

  return {
    version: "0.0.2",
    running: true,
    paused: store.paused,
    state: store.paused ? "paused" : "active",
    mode: store.config.mode,
    pid: 4820,
    rss_kb: 6420,
    uptime_s: 315,
    api_level: 36,
    ca_mode: "apex_conscrypt",
    ca_hash: "0cc77c5a",
    ca_mounted: true,
    system_clean: true,
    net_backend: "ebpf",
    theme_mode: store.appliedTheme,
    media_engine_running: !store.paused,
    rules_version: store.rulesVersion,
    listen_addr: store.config.stealth.dual_stack_ipv6 ? "[::]:8443" : "127.0.0.1:8443",
    targets: [
      {
        key: "youtube",
        package: "com.google.android.youtube",
        enabled: store.config.targets.youtube,
        installed: true,
        uids: [10291]
      },
      {
        key: "youtube_music",
        package: "com.google.android.apps.youtube.music",
        enabled: store.config.targets.youtube_music,
        installed: false,
        uids: []
      }
    ],
    stats: {
      requests_total: 0,
      requests_mutated: 0,
      passthrough_conns: 0,
      ads_blocked: 0,
      shorts_filtered: 0,
      segments_skipped: 0,
      time_saved_ms: 0,
      ryd_injected: 0,
      dearrow_applied: 0,
      ai_channels_filtered: store.aiChannelsFiltered,
      ai_list_entries: store.aiListEntries,
      daily_videos_today: store.dailyVideosToday,
      daily_video_limit: store.config.feed.daily_video_limit,
      titles_restored: store.titlesRestored,
      usernames_resolved: store.usernamesResolved,
      shorts_rewritten: store.shortsRewritten,
      sni_parse_misses: 0,
      ai_artists_entries: store.aiArtistsEntries
    },
    sleep_timer: {
      active: remainingS > 0,
      until_epoch_ms: store.sleepUntilMs,
      remaining_s: remainingS
    },
    ab_loop: { ...store.abLoop }
  };
}

function applyMockChange(change: Change): void {
  const store = getMockStore();
  switch (change.type) {
    case "set":
      store.config = previewChange({ status: OFFLINE_STATUS, config: store.config }, change).config;
      break;
    case "mode":
      store.config.mode = change.mode;
      store.config.feed.focus_mode = change.mode === "focus";
      store.config.playback.radio_mode = change.mode === "radio";
      break;
    case "theme-apply":
      store.appliedTheme = store.config.theme.mode;
      break;
    case "theme-clear":
      store.appliedTheme = "stock";
      break;
    default:
      store.paused = change.type === "pause";
  }
}

export const bridge = {
  isAvailable(): boolean {
    return hasKsuBridge() || isMockMode();
  },

  async loadState(): Promise<AppState> {
    if (isMockMode()) return { status: mockStatus(), config: deepClone(getMockStore().config) };
    if (!hasKsuBridge()) return { status: deepClone(OFFLINE_STATUS), config: deepClone(DEFAULT_CONFIG) };
    return execState([]);
  },

  /** Saves changes in order and returns the state the daemon ended up with. */
  async save(changes: Change[]): Promise<AppState> {
    if (!isMockMode()) return execState(changes);
    changes.forEach(applyMockChange);
    return this.loadState();
  },

  /** Settings as JSON text, without the ListenBrainz and Last.fm keys. */
  async exportConfig(): Promise<string> {
    if (hasKsuBridge() && !isMockMode()) return runCtl(["config", "export"]);
    const config = deepClone(isMockMode() ? getMockStore().config : DEFAULT_CONFIG);
    const integrations: Partial<DepurateConfig["integrations"]> = config.integrations;
    SECRET_KEYS.forEach((key) => delete integrations[key]);
    return JSON.stringify(config, null, 2);
  },

  async setSleepTimer(minutes: number): Promise<void> {
    const mins = Math.max(0, Math.round(minutes));
    if (isMockMode()) {
      getMockStore().sleepUntilMs = mins > 0 ? Date.now() + mins * 60_000 : 0;
      return;
    }
    await runCtl(["sleep-timer", String(mins)]);
  },

  async setAbLoop(mode: LoopMode, aMs: number, bMs: number): Promise<void> {
    if (isMockMode()) {
      const store = getMockStore();
      if (mode === "off") {
        store.abLoop = { active: false, mode: "off", a_ms: 0, b_ms: 0 };
      } else if (mode === "video") {
        store.abLoop = { active: true, mode: "video", a_ms: 0, b_ms: 0 };
      } else {
        store.abLoop = { active: true, mode: "ab", a_ms: aMs, b_ms: bMs };
      }
      return;
    }
    if (mode === "off") {
      await runCtl(["ab-loop", "0", "0"]);
    } else if (mode === "video") {
      await runCtl(["ab-loop", "video"]);
    } else {
      await runCtl(["ab-loop", String(Math.round(aMs)), String(Math.round(bMs))]);
    }
  },

  async resetDailyLimit(): Promise<void> {
    if (isMockMode()) {
      getMockStore().dailyVideosToday = 0;
      return;
    }
    await runCtl(["daily-reset"]);
  },

  async updateAiSList(): Promise<AiSListUpdateResponse> {
    if (isMockMode()) {
      const store = getMockStore();
      store.aiListEntries = store.config.integrations.ai_filter_warnlist ? 94820 : 89365;
      return { ok: true, entries: store.aiListEntries };
    }
    const out = await runCtl(["aislist", "update"]);
    try {
      const parsed = JSON.parse(out) as Partial<AiSListUpdateResponse>;
      return { ok: parsed.ok !== false, entries: Number(parsed.entries) || 0 };
    } catch {
      return { ok: true, entries: 0 };
    }
  },

  async updateAiArtists(): Promise<AiArtistsUpdateResponse> {
    if (isMockMode()) {
      const store = getMockStore();
      store.aiArtistsEntries = 1485;
      return { ok: true, entries: store.aiArtistsEntries };
    }
    const out = await runCtl(["ai-artists", "update"]);
    try {
      const parsed = JSON.parse(out) as Partial<AiArtistsUpdateResponse>;
      return { ok: parsed.ok !== false, entries: Number(parsed.entries) || 0 };
    } catch {
      return { ok: true, entries: 0 };
    }
  },

  async checkWatchHistoryDns(): Promise<DnsCheckResponse> {
    if (isMockMode()) {
      return {
        ok: true,
        host: "s.youtube.com",
        ips: ["142.250.185.78"],
        blocked: false,
        detail: "Resolved normally"
      };
    }
    const out = await runCtl(["dns-check"]);
    try {
      const parsed = JSON.parse(out) as Partial<DnsCheckResponse>;
      return {
        ok: Boolean(parsed.ok),
        host: parsed.host || "s.youtube.com",
        ips: Array.isArray(parsed.ips) ? parsed.ips.map(String) : [],
        blocked: Boolean(parsed.blocked),
        detail: parsed.detail || ""
      };
    } catch {
      return {
        ok: false,
        host: "s.youtube.com",
        ips: [],
        blocked: false,
        detail: out.trim()
      };
    }
  },

  async verifyStealth(): Promise<StealthVerifyResponse> {
    if (isMockMode()) {
      const st = mockStatus();
      return {
        ok: st.ca_mounted && st.net_backend !== "none",
        api_level: st.api_level,
        checks: [
          {
            id: "ca_stage",
            label: "Local certificate ready",
            ok: st.ca_mounted,
            detail: ""
          },
          {
            id: "ns_isolation",
            label: "Automatic per-app isolation",
            ok: true,
            detail: ""
          },
          {
            id: "uid_scope",
            label: "Limited to selected apps",
            ok: true,
            detail: ""
          },
          {
            id: "sni_passthrough",
            label: "Limited to YouTube addresses",
            ok: true,
            detail: ""
          },
          {
            id: "ca_perms",
            label: "Private key protection",
            ok: true,
            detail: ""
          }
        ]
      };
    }

    const out = await runCtl(["stealth", "verify", "--json"]);
    try {
      const parsed = JSON.parse(out) as StealthVerifyResponse;
      if (Array.isArray(parsed.checks)) return parsed;
    } catch {
      const lines = out
        .split(/\r?\n/)
        .map((line) => line.trim())
        .filter(Boolean);
      return {
        ok: !lines.some((line) => /fail|error|missing/i.test(line)),
        api_level: 0,
        checks: lines.map((line, idx) => ({
          id: `line_${idx}`,
          label: line,
          ok: !/fail|error|missing/i.test(line),
          detail: ""
        }))
      };
    }
    return { ok: false, api_level: 0, checks: [] };
  },

  async updateRules(url?: string): Promise<RulesUpdateResponse> {
    if (isMockMode()) {
      const store = getMockStore();
      const targetUrl = (url ?? store.config.integrations.rules_url).trim();
      if (!targetUrl) {
        throw new Error("No rules URL configured");
      }
      return { ok: true, version: store.rulesVersion, ad_markers: 64 };
    }
    const args = ["rules", "update"];
    if (url && url.trim()) args.push(url.trim());
    const out = (await runCtl(args)).trim();
    try {
      const parsed = JSON.parse(out) as Partial<RulesUpdateResponse>;
      return {
        ok: parsed.ok !== false,
        version: Number(parsed.version) || 1,
        ad_markers: Number(parsed.ad_markers) || 0
      };
    } catch {
      return { ok: true, version: 1, ad_markers: 0 };
    }
  },

  async importConfig(jsonText: string): Promise<void> {
    const parsed = JSON.parse(jsonText) as Partial<DepurateConfig>;
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
      throw new Error("Configuration must be a JSON object");
    }
    if (isMockMode()) {
      const store = getMockStore();
      const saved = Object.fromEntries(SECRET_KEYS.map((key) => [key, store.config.integrations[key]]));
      store.config = mergeConfig({
        ...parsed,
        integrations: { ...saved, ...parsed.integrations } as DepurateConfig["integrations"]
      });
      return;
    }
    const encoded = toBase64Utf8(JSON.stringify(parsed));
    const cmd = `printf '%s' ${shQuote(encoded)} | base64 -d | ${CTL_BIN} config import -`;
    const res = await execKsu(cmd);
    if (res.errno !== 0) {
      throw new Error((res.stderr || res.stdout || `exit ${res.errno}`).trim());
    }
  },

  async resetConfig(): Promise<void> {
    if (isMockMode()) {
      const store = getMockStore();
      store.config = deepClone(DEFAULT_CONFIG);
      store.appliedTheme = "stock";
      store.sleepUntilMs = 0;
      store.abLoop = { active: false, mode: "off", a_ms: 0, b_ms: 0 };
      store.dailyVideosToday = 0;
      return;
    }
    await runCtl(["config", "reset"]);
  },

  /** Saves a report for an issue on GitHub, and returns the file's name. */
  async saveReport(): Promise<string> {
    if (isMockMode()) return "depurate-report-preview.txt";
    const out = await runShell(`sh ${MODULE_DIR}/report.sh`, REPORT_TIMEOUT_MS);
    const path = /^Saved: (.+)$/m.exec(out)?.[1];
    if (!path) throw new Error(out.trim());
    return path.startsWith("/data/") ? path : path.slice(path.lastIndexOf("/") + 1);
  },

  /** Opens a new issue on GitHub in the browser, with the version and the phone filled in. */
  async openIssue(): Promise<void> {
    if (isMockMode()) {
      window.open(issueUrl("v0.0.2", "Preview, Android 16"), "_blank");
      return;
    }
    const names = ["ro.product.manufacturer", "ro.product.model", "ro.build.version.release"];
    const facts = [`sed -n 's/^version=//p' ${MODULE_DIR}/module.prop`, ...names.map((name) => `getprop ${name}`)];
    const [version, maker, model, android] = (await runShell(facts.join("; "))).split("\n");
    const url = issueUrl(version, `${maker} ${model}, Android ${android}`);
    await runShell(`am start -a android.intent.action.VIEW -d ${shQuote(url)}`);
  }
};

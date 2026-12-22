import type { ComponentChildren } from "preact";
import { useEffect, useId, useState } from "preact/hooks";
import { bridge } from "../../bridge";
import { LOCALES, type TranslateFn } from "../../i18n";
import type { DnsCheckResponse, LangCode, StealthVerifyResponse } from "../../types";
import { errorText } from "../../utils";
import { LoadingIndicator } from "../LoadingIndicator";
import { Button, FieldError, LabeledInput, onSubmit, RadioList, Sheet, Switches, useDraft, useSheet } from "./controls";

export function LanguageSheet({ current, onSelect }: { current: LangCode; onSelect: (code: LangCode) => void }) {
  const { t, close } = useSheet();
  return (
    <Sheet title="lang.title">
      <RadioList
        label={t("lang.title")}
        options={LOCALES.map(({ code, name, sub }) => ({ value: code, label: name, sub }))}
        value={current}
        onSelect={onSelect}
        onTap={close}
      />
    </Sheet>
  );
}

const CHECK_LABELS: Record<string, string> = {
  ca_mount: "check.label_ca",
  ca_path: "check.label_ca",
  ca_stage: "check.label_ca",
  perms: "check.label_perms",
  ca_perms: "check.label_perms",
  ns_isolation: "check.label_isolation",
  per_pid_ns: "check.label_isolation",
  global_clean: "check.label_isolation",
  system_clean: "check.label_isolation",
  netfilter: "check.label_scope",
  uid_scope: "check.label_scope",
  ebpf: "check.label_scope",
  sock_addr: "check.label_scope",
  sni_passthrough: "check.label_pass"
};

function CheckRow({ title, sub, ok }: { title: string; sub?: string; ok: boolean }) {
  const { t } = useSheet();
  return (
    <div class="seg-row">
      <span class="row-body">
        <span class="row-title">{title}</span>
        {sub ? <span class="row-sub">{sub}</span> : null}
      </span>
      <span class={`stealth-badge ${ok ? "ok" : "fail"}`}>{t(ok ? "check.ok" : "check.warn")}</span>
    </div>
  );
}

function dnsText(dns: DnsCheckResponse, t: TranslateFn): string {
  const result = dns.blocked ? "blocked" : dns.ok ? "ok" : "error";
  return t(`check.dns_${result}`, { host: dns.host });
}

interface CheckResult {
  report?: StealthVerifyResponse;
  dns?: DnsCheckResponse;
  error?: string;
}

async function runChecks(): Promise<CheckResult> {
  const [report, dns] = await Promise.allSettled([bridge.verifyStealth(), bridge.checkWatchHistoryDns()]);
  if (report.status === "rejected") return { error: errorText(report.reason) };
  const unknown = { ok: false, host: "s.youtube.com", ips: [], blocked: false, detail: "" };
  return { report: report.value, dns: dns.status === "fulfilled" ? dns.value : unknown };
}

export function ProtectionCheckSheet() {
  const { status, t, close } = useSheet();
  const [result, setResult] = useState<CheckResult | null>(null);
  const check = () => {
    setResult(null);
    void runChecks().then(setResult);
  };
  useEffect(check, []);

  const routed = ["ebpf", "iptables", "nft"].includes(status.net_backend);
  const report = result?.report;
  const dns = result?.dns;
  return (
    <Sheet
      title="check.title"
      subtitle={report && t(report.ok ? "check.all_ok" : "check.needs_attention")}
    >
      {result === null ? (
        <LoadingIndicator label={t("state.loading")} />
      ) : result.error !== undefined ? (
        <div class="dp-callout dp-callout-err" role="alert">
          <div class="dp-callout-body">
            {t("banner.error_prefix")} {result.error}
          </div>
          <button type="button" class="m3-btn m3-btn-tonal" onClick={check}>
            {t("action.retry")}
          </button>
        </div>
      ) : report && report.checks.length > 0 ? (
        <div class="seg-list">
          <CheckRow
            title={t("check.routing_label")}
            sub={t(`settings.routing_${routed ? status.net_backend : "none"}`)}
            ok={routed}
          />
          {dns ? <CheckRow title={t("check.dns_label")} sub={dnsText(dns, t)} ok={dns.ok && !dns.blocked} /> : null}
          {report.checks.map(({ id, label, ok }) => (
            <CheckRow key={id} title={CHECK_LABELS[id] ? t(CHECK_LABELS[id]) : label} ok={ok} />
          ))}
        </div>
      ) : (
        <div class="empty-box">{t("check.empty")}</div>
      )}
      <div class="sheet-actions">
        <button type="button" class="m3-btn m3-btn-tonal" onClick={check} disabled={result === null}>
          {t("action.refresh")}
        </button>
        <button type="button" class="m3-btn m3-btn-filled" onClick={close}>
          {t("action.close")}
        </button>
      </div>
    </Sheet>
  );
}

function Block({ title, danger, children }: { title: string; danger?: boolean; children: ComponentChildren }) {
  return (
    <div class="sheet-block">
      <span class={`sheet-field-lbl${danger ? " danger-text" : ""}`}>{title}</span>
      {children}
    </div>
  );
}

function RulesUrl({ onSave, onUpdate }: { onSave: (url: string) => void; onUpdate: (url: string) => void }) {
  const { config, t } = useSheet();
  const draft = useDraft({ url: config.integrations.rules_url });
  const url = draft.values.url.trim();
  return (
    <div class="sheet-block">
      <LabeledInput
        draft={draft}
        name="url"
        type="url"
        label={t("adv.rules_label")}
        placeholder={t("adv.rules_placeholder")}
      />
      <div class="sheet-actions" style={{ marginTop: "10px" }}>
        <Button look="tonal" onClick={() => onSave(url)}>
          {t("action.save")}
        </Button>
        <Button look="filled" disabled={!url} onClick={() => onUpdate(url)}>
          {t("adv.rules_update")}
        </Button>
      </div>
    </div>
  );
}

function isSettingsJson(text: string): boolean {
  try {
    const value: unknown = JSON.parse(text);
    return typeof value === "object" && value !== null && !Array.isArray(value);
  } catch {
    return false;
  }
}

function Backup({ onExport, onImport }: { onExport: () => void; onImport: (json: string) => Promise<void> }) {
  const { t } = useSheet();
  const fileId = useId();
  const textId = useId();
  const draft = useDraft({ json: "" });
  const { json } = draft.values;

  const readFile = async (e: Event) => {
    const file = (e.currentTarget as HTMLInputElement).files?.[0];
    if (file) draft.edit({ json: await file.text() });
  };
  const load = async () => {
    if (!isSettingsJson(json)) return draft.fail(t("adv.import_invalid"));
    await onImport(json);
    draft.edit({ json: "" });
  };
  return (
    <Block title={t("adv.sec_backup")}>
      <div class="auto-bar" style={{ marginBottom: "12px" }}>
        <div class="row-body">
          <span class="row-title">{t("adv.export")}</span>
          <span class="row-sub">{t("adv.export_sub")}</span>
        </div>
        <Button look="tonal-accent" onClick={onExport}>
          {t("adv.export")}
        </Button>
      </div>
      <form noValidate onSubmit={onSubmit(() => void load())} class="col-stack" style={{ gap: "10px" }}>
        <div>
          <label class="sheet-field-lbl" for={fileId}>
            {t("adv.import_file")}
          </label>
          <input id={fileId} type="file" class="file-input" accept=".json,application/json" onChange={readFile} />
        </div>
        <div>
          <label class="sheet-field-lbl" for={textId}>
            {t("adv.import_text")}
          </label>
          <textarea
            id={textId}
            class="expressive-textarea"
            placeholder='{"mode": "normal"}'
            value={json}
            aria-invalid={draft.error ? "true" : undefined}
            onInput={(e) => draft.edit({ json: e.currentTarget.value })}
          />
          <FieldError text={draft.error} />
        </div>
        <div class="sheet-actions">
          <Button look="filled" disabled={!json.trim()}>
            {t("adv.import_btn")}
          </Button>
        </div>
      </form>
    </Block>
  );
}

function Reset({ onReset }: { onReset: () => void }) {
  const { t, close } = useSheet();
  const [asking, setAsking] = useState(false);
  const reset = () => {
    onReset();
    close();
  };
  return (
    <Block title={t("adv.reset_title")} danger>
      <p class="preset-hint" style={{ margin: "0 4px 10px" }}>
        {t("adv.reset_desc")}
      </p>
      <div class="sheet-actions">
        {asking ? (
          <button type="button" class="m3-btn m3-btn-tonal" onClick={() => setAsking(false)}>
            {t("action.cancel")}
          </button>
        ) : null}
        <Button key={asking ? "confirm" : "ask"} look="danger" onClick={asking ? reset : () => setAsking(true)}>
          {t(asking ? "adv.reset_confirm" : "adv.reset_title")}
        </Button>
      </div>
    </Block>
  );
}

interface AdvancedSheetProps {
  onSaveRulesUrl: (url: string) => void;
  onUpdateRules: (url: string) => void;
  onExport: () => void;
  onImport: (json: string) => Promise<void>;
  onReset: () => void;
}

export function AdvancedSheet(props: AdvancedSheetProps) {
  return (
    <Sheet title="adv.title">
      <Switches items={[["stealth.dual_stack_ipv6", "adv.ipv6", "adv.ipv6_sub"]]} />
      <RulesUrl onSave={props.onSaveRulesUrl} onUpdate={props.onUpdateRules} />
      <Backup onExport={props.onExport} onImport={props.onImport} />
      <Reset onReset={props.onReset} />
    </Sheet>
  );
}

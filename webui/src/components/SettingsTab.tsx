import { LOCALES } from "../i18n";
import type { TranslateFn } from "../i18n";
import type { LangCode, StatusResponse, UiTheme, DepurateConfig } from "../types";
import {
  IconAlert,
  IconLanguage,
  IconMusic,
  IconOverview,
  IconRefresh,
  IconSchedule,
  IconSettings,
  IconVideo
} from "./Icons";
import { ActionRow, SwitchRow } from "./SwitchRow";

interface SettingsTabProps {
  config: DepurateConfig;
  status: StatusResponse;
  lang: LangCode;
  uiTheme: UiTheme;
  busy: boolean;
  rulesUpdating: boolean;
  canAct: boolean;
  t: TranslateFn;
  onConfigSet: (dotPath: string, value: unknown) => void;
  onUpdateRules: () => void;
  onChangeUiTheme: (theme: UiTheme) => void;
  onOpenLanguage: () => void;
  onOpenCheck: () => void;
  onOpenAdvanced: () => void;
  onOpenReport: () => void;
}

export function SettingsTab({
  config,
  status,
  lang,
  uiTheme,
  busy,
  rulesUpdating,
  canAct,
  t,
  onConfigSet,
  onUpdateRules,
  onChangeUiTheme,
  onOpenLanguage,
  onOpenCheck,
  onOpenAdvanced,
  onOpenReport
}: SettingsTabProps) {
  const disabled = busy || !canAct;
  const currentLocale = LOCALES.find((item) => item.code === lang) ?? LOCALES[0];
  const rulesVersion = status.rules_version > 0 ? status.rules_version : 1;

  const routingSubtitle = !status.running
    ? undefined
    : status.net_backend === "ebpf"
      ? t("settings.routing_ebpf")
      : status.net_backend === "iptables"
        ? t("settings.routing_iptables")
        : status.net_backend === "nft"
          ? t("settings.routing_nft")
          : t("settings.routing_none");

  const isInstalled = (key: string, pkg: string) =>
    Boolean(status.targets.find((item) => item.key === key || item.package === pkg)?.installed);

  const themeOptions: UiTheme[] = ["auto", "light", "dark"];

  return (
    <div class="dp-narrow">
      <div class="flow-columns">
        <section class="seg-section">
          <h2 class="sec-overline">{t("settings.sec_apps")}</h2>
          <div class="seg-list">
            <SwitchRow
              title={t("settings.video_app")}
              subtitle={
                isInstalled("youtube", "com.google.android.youtube")
                  ? t("settings.installed")
                  : t("settings.not_installed")
              }
              leading={<IconVideo className="dp-ico" />}
              badgeTone={config.targets.youtube ? "primary" : "neutral"}
              checked={config.targets.youtube}
              disabled={disabled}
              onChange={(v) => onConfigSet("targets.youtube", v)}
            />
            <SwitchRow
              title={t("settings.music_app")}
              subtitle={
                isInstalled("youtube_music", "com.google.android.apps.youtube.music")
                  ? t("settings.installed")
                  : t("settings.not_installed")
              }
              leading={<IconMusic className="dp-ico" />}
              badgeTone={config.targets.youtube_music ? "primary" : "neutral"}
              checked={config.targets.youtube_music}
              disabled={disabled}
              onChange={(v) => onConfigSet("targets.youtube_music", v)}
            />
          </div>
        </section>

        <section class="seg-section">
          <h2 class="sec-overline">{t("settings.webui_theme")}</h2>
          <div class="conn-group" role="group" aria-label={t("settings.webui_theme")}>
            {themeOptions.map((opt) => (
              <button
                key={opt}
                type="button"
                class={`conn-btn${uiTheme === opt ? " selected" : ""}`}
                aria-pressed={uiTheme === opt}
                onClick={() => onChangeUiTheme(opt)}
              >
                {t(`settings.webui_${opt}`)}
              </button>
            ))}
          </div>
        </section>

        <section class="seg-section">
          <h2 class="sec-overline">{t("settings.sec_protection")}</h2>
          <div class="seg-list">
            <ActionRow
              title={t("settings.language")}
              value={currentLocale.name}
              leading={<IconLanguage className="dp-ico" />}
              badgeTone="neutral"
              onClick={onOpenLanguage}
            />
            <ActionRow
              title={t("settings.check_protection")}
              subtitle={routingSubtitle}
              leading={<IconOverview className="dp-ico" />}
              badgeTone="neutral"
              disabled={disabled}
              onClick={onOpenCheck}
            />
            <SwitchRow
              title={t("settings.rules_auto")}
              leading={<IconSchedule className="dp-ico" />}
              badgeTone={config.integrations.rules_auto_update ? "primary" : "neutral"}
              checked={config.integrations.rules_auto_update}
              disabled={disabled}
              onChange={(v) => onConfigSet("integrations.rules_auto_update", v)}
            />
            <button
              type="button"
              class="seg-row clickable"
              disabled={disabled || rulesUpdating}
              aria-busy={rulesUpdating}
              onClick={onUpdateRules}
            >
              <span class="circle-badge" aria-hidden="true">
                <IconRefresh className="dp-ico" />
              </span>
              <span class="row-body">
                <span class="row-title">
                  {rulesUpdating ? t("settings.rules_updating") : t("settings.rules_update")}
                </span>
              </span>
              <span class="row-value mono">v{rulesVersion}</span>
            </button>
            <ActionRow
              title={t("settings.backup_adv")}
              leading={<IconSettings className="dp-ico" />}
              badgeTone="neutral"
              disabled={disabled}
              onClick={onOpenAdvanced}
            />
            <ActionRow
              title={t("settings.report")}
              leading={<IconAlert className="dp-ico" />}
              badgeTone="neutral"
              disabled={!canAct}
              onClick={onOpenReport}
            />
          </div>
        </section>

        <footer class="about-card">
          <div class="about-left">
            <span class="circle-badge badge-primary" aria-hidden="true">
              <img src="./logo.svg" width={26} height={26} alt="" />
            </span>
            <div>
              <div class="about-title">{t("app.name")}</div>
              <div class="about-sub">
                v{status.version || "0.0.2"} · {t("settings.about_lic")} · RabehX
              </div>
            </div>
          </div>
        </footer>
      </div>
    </div>
  );
}

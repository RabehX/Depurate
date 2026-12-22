import { useCallback, useEffect, useRef, useState } from "preact/hooks";
import { bridge, hasKsuBridge, isMockMode, previewChange, type AppState, type Change } from "./bridge";
import { applyLangToDocument, detectInitialLang, translate } from "./i18n";
import {
  DEFAULT_CONFIG,
  OFFLINE_STATUS,
  type LangCode,
  type PresetMode,
  type UiTheme,
  type DepurateConfig
} from "./types";
import { copyToClipboard, downloadTextFile, errorText } from "./utils";
import { AppearanceTab } from "./components/AppearanceTab";
import { FeaturesTab, type FeatureSheetId } from "./components/FeaturesTab";
import { LoadingIndicator } from "./components/LoadingIndicator";
import {
  IconAlert,
  IconFilters,
  IconMenu,
  IconRefresh,
  IconSettings,
  IconTheme
} from "./components/Icons";
import { SettingsTab } from "./components/SettingsTab";

// Ask for the state while the page is still being drawn instead of after it.
const firstState = bridge.loadState();
firstState.catch(() => {});

const loadSheets = () => import("./components/sheets");
type SheetsModule = Awaited<ReturnType<typeof loadSheets>>;

type TabId = "features" | "appearance" | "settings";
type SheetId = FeatureSheetId | "language" | "check" | "advanced" | "report";

function readInitialUiTheme(): UiTheme {
  try {
    const val = localStorage.getItem("depurate.uiTheme");
    if (val === "light" || val === "dark") return val;
  } catch {}
  return "auto";
}

function applyUiTheme(theme: UiTheme): void {
  if (theme === "auto") {
    delete document.documentElement.dataset.theme;
  } else {
    document.documentElement.dataset.theme = theme;
  }
  try {
    localStorage.setItem("depurate.uiTheme", theme);
  } catch {}
}

export function App() {
  const [tab, setTab] = useState<TabId>("features");
  const [lang, setLang] = useState<LangCode>(() => detectInitialLang());
  const [uiTheme, setUiTheme] = useState<UiTheme>(() => readInitialUiTheme());
  const [isRail, setIsRail] = useState(() =>
    typeof window !== "undefined" ? window.matchMedia("(min-width: 600px)").matches : false
  );
  const [railExpanded, setRailExpanded] = useState(() =>
    typeof window !== "undefined" ? window.matchMedia("(min-width: 1200px)").matches : false
  );

  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [updatingAi, setUpdatingAi] = useState(false);
  const [updatingAiArtists, setUpdatingAiArtists] = useState(false);
  const [rulesUpdating, setRulesUpdating] = useState(false);
  const [errorMsg, setErrorMsg] = useState("");
  const [{ status, config }, setAppState] = useState<AppState>({
    status: OFFLINE_STATUS,
    config: DEFAULT_CONFIG
  });
  // Changes already shown on screen but not yet saved, and the chain that saves them in order.
  const unsavedRef = useRef<Change[]>([]);
  const savingRef = useRef<Promise<unknown>>(Promise.resolve());

  const [activeSheet, setActiveSheet] = useState<SheetId | null>(null);
  const [Sheets, setSheets] = useState<SheetsModule | null>(null);
  const [toast, setToast] = useState("");
  const toastTimerRef = useRef<number | null>(null);

  const mock = isMockMode();
  const canAct = bridge.isAvailable();

  const t = useCallback(
    (key: string, params?: Record<string, string | number>) => translate(lang, key, params),
    [lang]
  );

  const showToast = useCallback((message: string) => {
    setToast("");
    window.requestAnimationFrame(() => setToast(message));
    if (toastTimerRef.current !== null) window.clearTimeout(toastTimerRef.current);
    toastTimerRef.current = window.setTimeout(() => setToast(""), 2400);
  }, []);

  useEffect(() => {
    applyLangToDocument(lang);
  }, [lang]);

  useEffect(() => {
    applyUiTheme(uiTheme);
  }, [uiTheme]);

  useEffect(() => {
    const mqRail = window.matchMedia("(min-width: 600px)");
    const mqWide = window.matchMedia("(min-width: 1200px)");
    const sync = () => {
      setIsRail(mqRail.matches);
      if (!mqRail.matches) setRailExpanded(false);
      else if (mqWide.matches) setRailExpanded(true);
    };
    mqRail.addEventListener("change", sync);
    mqWide.addEventListener("change", sync);
    return () => {
      mqRail.removeEventListener("change", sync);
      mqWide.removeEventListener("change", sync);
    };
  }, []);

  // One root command at a time: each save rewrites the whole config file, so overlapping
  // saves could drop a change.
  const inOrder = useCallback(<T,>(task: () => Promise<T>): Promise<T> => {
    const next = savingRef.current.then(task, task);
    savingRef.current = next.catch(() => {});
    return next;
  }, []);

  // A reply that predates a newer tap must not undo what that tap shows.
  const showSaved = useCallback((next: AppState) => {
    if (unsavedRef.current.length === 0) setAppState(next);
  }, []);

  const loadAll = useCallback(async (isInitial = false) => {
    if (isInitial) setLoading(true);
    setErrorMsg("");
    try {
      showSaved(await inOrder(() => (isInitial ? firstState : bridge.loadState())));
    } catch (err) {
      setErrorMsg(errorText(err));
    } finally {
      if (isInitial) setLoading(false);
    }
  }, [inOrder, showSaved]);

  useEffect(() => {
    void loadAll(true);
  }, [loadAll]);

  useEffect(() => {
    if (loading || Sheets) return;
    loadSheets().then(
      (loaded) => setSheets(() => loaded),
      (err) => setErrorMsg(errorText(err))
    );
  }, [loading, Sheets]);

  const runAction = useCallback(
    async (fn: () => Promise<AppState | void>, successMessage?: string) => {
      setBusy(true);
      setErrorMsg("");
      try {
        showSaved(await inOrder(async () => (await fn()) ?? bridge.loadState()));
        if (successMessage) showToast(successMessage);
      } catch (err) {
        setErrorMsg(errorText(err));
      } finally {
        setBusy(false);
      }
    },
    [inOrder, showSaved, showToast]
  );

  /** Shows changes at once and saves them in the background; taps made meanwhile join one save. */
  const change = (changes: Change[], successMessage?: string) => {
    setErrorMsg("");
    setAppState((prev) => changes.reduce(previewChange, prev));
    unsavedRef.current.push(...changes);
    void inOrder(async () => {
      const batch = unsavedRef.current.splice(0);
      if (batch.length === 0) return;
      try {
        showSaved(await bridge.save(batch));
        if (successMessage) showToast(successMessage);
      } catch (err) {
        unsavedRef.current = [];
        const message = errorText(err);
        await bridge.loadState().then(showSaved, () => {});
        setErrorMsg(message);
      }
    });
  };

  const handleTogglePause = () => {
    if (status.paused) change([{ type: "resume" }], t("toast.resumed"));
    else change([{ type: "pause" }], t("toast.paused"));
  };

  const handleSelectMode = (mode: PresetMode) => {
    change([{ type: "mode", mode }], t("toast.mode", { mode: t(`home.mode_${mode}`) }));
  };

  const setValues = (values: Record<string, unknown>): Change[] =>
    Object.entries(values).map(([path, value]) => ({ type: "set", path, value }));

  const handleConfigSet = (dotPath: string, value: unknown) => {
    change(setValues({ [dotPath]: value }), t("toast.saved"));
  };

  const handleToggleAds = (enabled: boolean) => {
    change(setValues({ "playback.block_ads": enabled, "feed.hide_feed_ads": enabled }), t("toast.saved"));
  };

  const handleResetDaily = () => {
    void runAction(() => bridge.resetDailyLimit(), t("toast.daily_reset"));
  };

  const handleUpdateAiSList = async () => {
    setUpdatingAi(true);
    setErrorMsg("");
    try {
      const res = await bridge.updateAiSList();
      await loadAll(false);
      showToast(t("toast.aislist_updated", { n: res.entries.toLocaleString() }));
    } catch (err) {
      setErrorMsg(errorText(err));
    } finally {
      setUpdatingAi(false);
    }
  };

  const handleUpdateAiArtists = async () => {
    setUpdatingAiArtists(true);
    setErrorMsg("");
    try {
      const res = await bridge.updateAiArtists();
      await loadAll(false);
      showToast(t("toast.ai_artists_updated", { n: res.entries.toLocaleString() }));
    } catch (err) {
      setErrorMsg(errorText(err));
      showToast(t("toast.ai_artists_failed"));
    } finally {
      setUpdatingAiArtists(false);
    }
  };

  const handleUpdateRules = async (customUrl?: string) => {
    setRulesUpdating(true);
    setErrorMsg("");
    try {
      if (customUrl !== undefined) {
        await inOrder(() => bridge.save(setValues({ "integrations.rules_url": customUrl })));
      }
      const res = await bridge.updateRules(customUrl);
      await loadAll(false);
      showToast(t("toast.rules_updated", { v: res.version }));
    } catch (err) {
      setErrorMsg(errorText(err));
      showToast(t("toast.rules_failed"));
    } finally {
      setRulesUpdating(false);
    }
  };

  const handleApplyTheme = (next: DepurateConfig["theme"]) => {
    void runAction(
      () =>
        bridge.save([
          ...setValues({
            "theme.mode": next.mode,
            "theme.custom_bg": next.custom_bg,
            "theme.custom_surface": next.custom_surface,
            "theme.seekbar_color": next.seekbar_color,
            "theme.hide_player_button_bg": next.hide_player_button_bg
          }),
          { type: "theme-apply" }
        ]),
      t("toast.theme_applied")
    );
  };

  const handleClearTheme = () => {
    void runAction(
      () =>
        bridge.save([
          { type: "theme-clear" },
          ...setValues({
            "theme.mode": "stock",
            "theme.seekbar_color": "",
            "theme.hide_player_button_bg": false
          })
        ]),
      t("toast.theme_reset")
    );
  };

  const handleExportConfig = async () => {
    setBusy(true);
    setErrorMsg("");
    try {
      const json = await bridge.exportConfig();
      downloadTextFile("depurate-config.json", json, "application/json");
      await copyToClipboard(json);
      showToast(t("toast.exported"));
    } catch (err) {
      setErrorMsg(errorText(err));
    } finally {
      setBusy(false);
    }
  };

  const handleSelectLanguage = (code: LangCode) => {
    setLang(code);
    if (canAct) {
      change(setValues({ "ui.language": code }));
    }
  };

  const renderSheet = (S: SheetsModule, sheet: SheetId) => {
    switch (sheet) {
      case "quality":
        return <S.QualitySheet />;
      case "sound":
        return <S.SoundSheet />;
      case "playback":
        return (
          <S.PlaybackSheet
            onSetSleep={(mins) =>
              void runAction(
                () => bridge.setSleepTimer(mins),
                mins > 0 ? t("toast.sleep_set", { m: mins }) : t("toast.sleep_off")
              )
            }
            onSetLoop={(mode, startMs, endMs) =>
              void runAction(() => bridge.setAbLoop(mode, startMs, endMs), t("toast.loop_saved"))
            }
          />
        );
      case "musicFilter":
        return <S.MusicFilterSheet updating={updatingAiArtists} onUpdate={() => void handleUpdateAiArtists()} />;
      case "scrobble":
        return <S.ScrobbleSheet />;
      case "shorts":
        return <S.ShortsSheet />;
      case "homeTabs":
        return <S.HomeTabsSheet />;
      case "clutter":
        return <S.ClutterSheet />;
      case "sponsorsTitles":
        return <S.SponsorsTitlesSheet updating={updatingAi} onUpdate={() => void handleUpdateAiSList()} />;
      case "dailyPrivacy":
        return <S.DailyPrivacySheet onReset={handleResetDaily} />;
      case "language":
        return <S.LanguageSheet current={lang} onSelect={handleSelectLanguage} />;
      case "check":
        return <S.ProtectionCheckSheet />;
      case "report":
        return <S.ReportSheet />;
      case "advanced":
        return (
          <S.AdvancedSheet
            onSaveRulesUrl={(url) => change(setValues({ "integrations.rules_url": url }), t("toast.rules_saved"))}
            onUpdateRules={(url) => void handleUpdateRules(url)}
            onExport={() => void handleExportConfig()}
            onImport={(json) => runAction(() => bridge.importConfig(json), t("toast.imported"))}
            onReset={() => void runAction(() => bridge.resetConfig(), t("toast.reset_done"))}
          />
        );
    }
  };

  const selectTab = useCallback((next: TabId) => {
    setTab(next);
    window.scrollTo({ top: 0, behavior: "instant" as ScrollBehavior });
  }, []);

  const navItems: { id: TabId; label: string; icon: preact.ComponentChildren }[] = [
    { id: "features", label: t("nav.features"), icon: <IconFilters /> },
    { id: "appearance", label: t("nav.appearance"), icon: <IconTheme /> },
    { id: "settings", label: t("nav.settings"), icon: <IconSettings /> }
  ];

  const pageHeading =
    tab === "features"
      ? t("nav.features")
      : tab === "appearance"
        ? t("nav.appearance")
        : t("nav.settings");

  return (
    <div class={`dp-shell ${isRail ? "is-rail" : "is-compact"}`}>
      <a href="#main-content" class="skip-link">
        {t("skip.main")}
      </a>

      {isRail ? (
        <nav class={`dp-rail${railExpanded ? " expanded" : ""}`} aria-label={t("nav.label")}>
          <div class="rail-top">
            {railExpanded ? (
              <div class="rail-brand-wrap">
                <img
                  src="./logo.svg"
                  width={30}
                  height={30}
                  alt="Depurate"
                  class="hdr-logo"
                  style={{ width: "30px", height: "30px" }}
                />
                <span class="rail-brand">{t("app.name")}</span>
              </div>
            ) : null}
            <button
              type="button"
              class="m3-icon-btn ghost"
              aria-expanded={railExpanded}
              aria-label={railExpanded ? t("nav.collapse") : t("nav.expand")}
              onClick={() => setRailExpanded((prev) => !prev)}
            >
              <IconMenu />
            </button>
          </div>

          <div class="rail-nav-list">
            {navItems.map((item) => {
              const active = tab === item.id;
              return (
                <button
                  key={item.id}
                  type="button"
                  class={`rail-item${active ? " active" : ""}`}
                  aria-current={active ? "page" : undefined}
                  aria-label={item.label}
                  onClick={() => selectTab(item.id)}
                >
                  <span class="nav-pill">{item.icon}</span>
                  <span class="nav-lbl">{item.label}</span>
                </button>
              );
            })}
          </div>
        </nav>
      ) : null}

      <div class="dp-workspace">
        {tab === "features" ? (
          <h1 class="sr-only">{pageHeading}</h1>
        ) : (
          <header class="dp-page-hdr">
            <div class="page-title-block">
              <div class="page-title-text">
                <h1 class="page-title">{pageHeading}</h1>
              </div>
            </div>

            <div class="hdr-actions">
              <button
                type="button"
                class="m3-icon-btn ghost"
                aria-label={t("action.refresh")}
                title={t("action.refresh")}
                disabled={busy}
                onClick={() => void loadAll(false)}
              >
                <IconRefresh className="dp-ico" />
              </button>
            </div>
          </header>
        )}

        <main
          id="main-content"
          class={`dp-main${tab === "features" ? " has-search" : ""}`}
          tabIndex={-1}
        >
          {mock && tab === "features" ? <p class="page-sub preview-note">{t("app.preview_badge")}</p> : null}
          {!hasKsuBridge() && !mock ? (
            <div class="dp-callout dp-callout-warn" role="status">
              <IconAlert className="dp-ico" />
              <div class="dp-callout-body">{t("banner.no_bridge")}</div>
              <button
                type="button"
                class="m3-btn m3-btn-tonal"
                disabled={busy}
                onClick={() => void loadAll(false)}
              >
                {t("action.refresh")}
              </button>
            </div>
          ) : null}

          {errorMsg ? (
            <div class="dp-callout dp-callout-err" role="alert">
              <IconAlert className="dp-ico" />
              <div class="dp-callout-body">
                {t("banner.error_prefix")} {errorMsg}
              </div>
              <button
                type="button"
                class="m3-btn m3-btn-tonal"
                disabled={busy}
                onClick={() => void loadAll(false)}
              >
                {t("action.retry")}
              </button>
            </div>
          ) : null}

          {loading ? (
            <LoadingIndicator label={t("state.loading")} />
          ) : tab === "features" ? (
            <FeaturesTab
              config={config}
              status={status}
              busy={busy}
              canAct={canAct}
              t={t}
              onSelectMode={handleSelectMode}
              onToggleAds={handleToggleAds}
              onTogglePause={handleTogglePause}
              onRefresh={() => void loadAll(false)}
              onConfigSet={handleConfigSet}
              onClearSleep={() =>
                void runAction(() => bridge.setSleepTimer(0), t("toast.sleep_off"))
              }
              onClearLoop={() =>
                void runAction(() => bridge.setAbLoop("off", 0, 0), t("toast.loop_saved"))
              }
              onResetDaily={handleResetDaily}
              onOpenSheet={setActiveSheet}
              onOpenTab={selectTab}
            />
          ) : tab === "appearance" ? (
            <AppearanceTab
              config={config}
              status={status}
              busy={busy}
              canAct={canAct}
              t={t}
              onApplyTheme={handleApplyTheme}
              onClearTheme={handleClearTheme}
            />
          ) : (
            <SettingsTab
              config={config}
              status={status}
              lang={lang}
              uiTheme={uiTheme}
              busy={busy}
              rulesUpdating={rulesUpdating}
              canAct={canAct}
              t={t}
              onConfigSet={handleConfigSet}
              onUpdateRules={() => void handleUpdateRules()}
              onChangeUiTheme={setUiTheme}
              onOpenLanguage={() => setActiveSheet("language")}
              onOpenCheck={() => setActiveSheet("check")}
              onOpenAdvanced={() => setActiveSheet("advanced")}
              onOpenReport={() => setActiveSheet("report")}
            />
          )}
        </main>
      </div>

      {!isRail ? (
        <nav class="dp-bottom-nav" aria-label={t("nav.label")}>
          {navItems.map((item) => {
            const active = tab === item.id;
            return (
              <button
                key={item.id}
                type="button"
                class={`nav-btn${active ? " active" : ""}`}
                aria-current={active ? "page" : undefined}
                onClick={() => selectTab(item.id)}
              >
                <span class="nav-pill">{item.icon}</span>
                <span class="nav-lbl">{item.label}</span>
              </button>
            );
          })}
        </nav>
      ) : null}

      {Sheets && activeSheet ? (
        <Sheets.SheetContext.Provider
          value={{
            config,
            status,
            busy: busy || rulesUpdating,
            t,
            set: handleConfigSet,
            close: () => setActiveSheet(null)
          }}
        >
          {renderSheet(Sheets, activeSheet)}
        </Sheets.SheetContext.Provider>
      ) : null}

      <div class="dp-toast" role="status" aria-live="polite" aria-atomic="true" hidden={!toast}>
        {toast}
      </div>
    </div>
  );
}

import { useId, useMemo, useRef, useState } from "preact/hooks";
import { SEARCH_INDEX, normalizeQuery, type SearchNavTarget } from "../searchIndex";
import { activeSettings, describe } from "../featureSummary";
import type { TranslateFn } from "../i18n";
import type { PresetMode, StatusResponse, DepurateConfig } from "../types";
import { formatDuration, formatTimestampMs } from "../utils";
import {
  IconAudio,
  IconBlock,
  IconClean,
  IconClose,
  IconHeadphones,
  IconLayout,
  IconLock,
  IconMusic,
  IconPlayback,
  IconRefresh,
  IconSearch,
  IconShorts,
  IconSkip,
  IconVideo
} from "./Icons";
import { StatusCard } from "./StatusCard";
import { ActionRow, SwitchRow } from "./SwitchRow";

export type FeatureSheetId =
  | "quality"
  | "sound"
  | "playback"
  | "shorts"
  | "homeTabs"
  | "clutter"
  | "sponsorsTitles"
  | "dailyPrivacy"
  | "musicFilter"
  | "scrobble";

type AppScope = "youtube" | "music";

interface FeaturesTabProps {
  config: DepurateConfig;
  status: StatusResponse;
  busy: boolean;
  canAct: boolean;
  t: TranslateFn;
  onSelectMode: (mode: PresetMode) => void;
  onToggleAds: (enabled: boolean) => void;
  onConfigSet: (dotPath: string, value: unknown) => void;
  onTogglePause: () => void;
  onRefresh: () => void;
  onClearSleep: () => void;
  onClearLoop: () => void;
  onResetDaily: () => void;
  onOpenSheet: (sheet: FeatureSheetId | "language" | "check" | "advanced" | "report") => void;
  onOpenTab: (tab: "appearance") => void;
}

export function FeaturesTab({
  config,
  status,
  busy,
  canAct,
  t,
  onSelectMode,
  onToggleAds,
  onConfigSet,
  onTogglePause,
  onRefresh,
  onClearSleep,
  onClearLoop,
  onResetDaily,
  onOpenSheet,
  onOpenTab
}: FeaturesTabProps) {
  const [scope, setScope] = useState<AppScope>("youtube");
  const [query, setQuery] = useState("");
  const searchId = useId();
  const ytTabId = useId();
  const musicTabId = useId();
  const panelId = useId();
  const modeHintId = useId();
  const ytTabRef = useRef<HTMLButtonElement>(null);
  const musicTabRef = useRef<HTMLButtonElement>(null);
  const disabled = busy || !canAct;

  const handleScopeKeyDown = (e: KeyboardEvent) => {
    const rtl = typeof document !== "undefined" && document.documentElement.dir === "rtl";
    const toggleKeys = ["ArrowLeft", "ArrowRight", "Home", "End"];
    if (!toggleKeys.includes(e.key)) return;
    e.preventDefault();
    let next: AppScope;
    if (e.key === "Home") {
      next = "youtube";
    } else if (e.key === "End") {
      next = "music";
    } else {
      const forward = rtl ? e.key === "ArrowLeft" : e.key === "ArrowRight";
      next = forward ? (scope === "youtube" ? "music" : "youtube") : (scope === "music" ? "youtube" : "music");
    }
    setScope(next);
    (next === "youtube" ? ytTabRef.current : musicTabRef.current)?.focus();
  };

  const presets: PresetMode[] = ["normal", "focus", "radio"];
  const adsEnabled = config.playback.block_ads || config.feed.hide_feed_ads;
  const hasActiveBars =
    status.sleep_timer.active || status.ab_loop.active || status.stats.daily_video_limit > 0;

  const ytmInstalled = Boolean(
    status.targets.find(
      (item) => item.key === "youtube_music" || item.package === "com.google.android.apps.youtube.music"
    )?.installed
  );

  const normQ = normalizeQuery(query);
  const searchResults = useMemo(() => {
    if (!normQ) return [];
    const tokens = normQ.split(/\s+/).filter(Boolean);
    return SEARCH_INDEX.filter((item) => {
      const hay = normalizeQuery(`${t(item.titleKey)} ${t(item.groupKey)} ${item.keywords}`);
      return tokens.every((tok) => hay.includes(tok));
    });
  }, [normQ, t]);

  const handleNavTarget = (target: SearchNavTarget) => {
    if (target.kind === "tab") {
      onOpenTab(target.tab);
    } else {
      onOpenSheet(target.sheet);
    }
  };

  const active = activeSettings(config, status, t);

  return (
    <div class="dp-narrow">
      <div class="search-row">
        <div class="m3-search-bar">
          <span class="m3-search-ico" aria-hidden="true">
            <IconSearch className="dp-ico" />
          </span>
          <label class="sr-only" for={searchId}>
            {t("search.placeholder")}
          </label>
          <input
            id={searchId}
            type="search"
            class="m3-search-input"
            placeholder={t("search.placeholder")}
            value={query}
            onInput={(e) => setQuery((e.currentTarget as HTMLInputElement).value)}
          />
          {query ? (
            <button
              type="button"
              class="m3-icon-btn ghost"
              aria-label={t("search.clear")}
              onClick={() => setQuery("")}
            >
              <IconClose className="dp-ico-sm" />
            </button>
          ) : null}
        </div>
        <button
          type="button"
          class="m3-icon-btn ghost"
          aria-label={t("action.refresh")}
          title={t("action.refresh")}
          disabled={busy}
          onClick={onRefresh}
        >
          <IconRefresh className="dp-ico" />
        </button>
      </div>

      <StatusCard
        status={status}
        busy={busy}
        canAct={canAct}
        t={t}
        onTogglePause={onTogglePause}
        onRefresh={onRefresh}
      />

      {normQ ? (
        searchResults.length === 0 ? (
          <div class="empty-box">
            <p style={{ margin: "0 0 10px" }}>{t("search.empty", { q: query.trim() })}</p>
            <button type="button" class="m3-btn m3-btn-tonal-accent" onClick={() => setQuery("")}>
              {t("search.clear")}
            </button>
          </div>
        ) : (
          <section class="seg-section" aria-live="polite">
            <h2 class="sec-overline">{t("search.results", { n: searchResults.length })}</h2>
            <div class="seg-list">
              {searchResults.map((item) =>
                item.kind === "toggle" ? (
                  <SwitchRow
                    key={item.id}
                    title={t(item.titleKey)}
                    subtitle={t(item.groupKey)}
                    checked={item.get(config)}
                    disabled={disabled}
                    onChange={(v) => onConfigSet(item.path, v)}
                  />
                ) : (
                  <ActionRow
                    key={item.id}
                    title={t(item.titleKey)}
                    subtitle={t(item.groupKey)}
                    disabled={disabled}
                    onClick={() => handleNavTarget(item.target)}
                  />
                )
              )}
            </div>
          </section>
        )
      ) : (
        <>
          {hasActiveBars ? (
            <div class="auto-bars">
              {status.sleep_timer.active ? (
                <div class="auto-bar">
                  <span>
                    {t("home.active_sleep", { time: formatDuration(status.sleep_timer.remaining_s) })}
                  </span>
                  <button
                    type="button"
                    class="m3-btn m3-btn-tonal-accent"
                    disabled={disabled}
                    onClick={onClearSleep}
                  >
                    {t("action.turn_off")}
                  </button>
                </div>
              ) : null}

              {status.ab_loop.active ? (
                <div class="auto-bar">
                  <span>
                    {status.ab_loop.mode === "video"
                      ? t("home.active_loop_video")
                      : t("home.active_loop_ab", {
                          a: formatTimestampMs(status.ab_loop.a_ms),
                          b: formatTimestampMs(status.ab_loop.b_ms)
                        })}
                  </span>
                  <button
                    type="button"
                    class="m3-btn m3-btn-tonal-accent"
                    disabled={disabled}
                    onClick={onClearLoop}
                  >
                    {t("action.turn_off")}
                  </button>
                </div>
              ) : null}

              {status.stats.daily_video_limit > 0 ? (
                <div class="auto-bar">
                  <span>
                    {t("home.active_daily", {
                      used: status.stats.daily_videos_today,
                      limit: status.stats.daily_video_limit
                    })}
                  </span>
                  <button
                    type="button"
                    class="m3-btn m3-btn-tonal-accent"
                    disabled={disabled}
                    onClick={onResetDaily}
                  >
                    {t("action.reset")}
                  </button>
                </div>
              ) : null}
            </div>
          ) : null}

          <div class="scope-switcher">
            <div
              class="conn-group"
              role="tablist"
              aria-label={t("feat.app_scope")}
              onKeyDown={handleScopeKeyDown}
            >
              <button
                ref={ytTabRef}
                id={ytTabId}
                type="button"
                role="tab"
                tabIndex={scope === "youtube" ? 0 : -1}
                aria-selected={scope === "youtube"}
                aria-controls={panelId}
                class={`conn-btn${scope === "youtube" ? " selected" : ""}`}
                onClick={() => setScope("youtube")}
              >
                {t("feat.scope_youtube")}
              </button>
              <button
                ref={musicTabRef}
                id={musicTabId}
                type="button"
                role="tab"
                tabIndex={scope === "music" ? 0 : -1}
                aria-selected={scope === "music"}
                aria-controls={panelId}
                class={`conn-btn${scope === "music" ? " selected" : ""}`}
                onClick={() => setScope("music")}
              >
                {t("feat.scope_music")}
              </button>
            </div>
          </div>

          <div
            id={panelId}
            class="flow-columns"
            role="tabpanel"
            aria-labelledby={scope === "youtube" ? ytTabId : musicTabId}
          >
            {scope === "youtube" ? (
            <>
              <section class="seg-section span-all">
                <h2 class="sec-overline">{t("home.mode_title")}</h2>
                <div class="conn-group" role="group" aria-label={t("home.mode_title")} aria-describedby={modeHintId}>
                  {presets.map((mode) => (
                    <button
                      key={mode}
                      type="button"
                      class={`conn-btn${status.mode === mode ? " selected" : ""}`}
                      aria-pressed={status.mode === mode}
                      disabled={disabled}
                      onClick={() => onSelectMode(mode)}
                    >
                      {t(`home.mode_${mode}`)}
                    </button>
                  ))}
                </div>
                <p id={modeHintId} class="preset-hint">
                  {t(`home.mode_${status.mode}_desc`)}
                </p>
              </section>

              <section class="seg-section">
                <h2 class="sec-overline">{t("home.quick_title")}</h2>
                <div class="seg-list">
                  <SwitchRow
                    title={t("home.block_ads")}
                    leading={<IconBlock className="dp-ico" />}
                    badgeTone={adsEnabled ? "primary" : "neutral"}
                    checked={adsEnabled}
                    disabled={disabled}
                    onChange={onToggleAds}
                  />
                  <SwitchRow
                    title={t("home.background_play")}
                    leading={<IconHeadphones className="dp-ico" />}
                    badgeTone={config.playback.background_play ? "primary" : "neutral"}
                    checked={config.playback.background_play}
                    disabled={disabled}
                    onChange={(v) => onConfigSet("playback.background_play", v)}
                  />
                </div>
              </section>

              <section class="seg-section">
                <h2 class="sec-overline">{t("feat.sec_watching")}</h2>
                <div class="seg-list">
                  <ActionRow
                    title={t("feat.quality")}
                    leading={<IconVideo className="dp-ico" />}
                    subtitle={describe(active.quality, "feat.quality_hint", t)}
                    badgeTone={active.quality.length > 0 ? "primary" : "neutral"}
                    disabled={disabled}
                    onClick={() => onOpenSheet("quality")}
                  />
                  <ActionRow
                    title={t("feat.sound")}
                    leading={<IconAudio className="dp-ico" />}
                    subtitle={describe(active.sound, "feat.sound_hint", t)}
                    badgeTone={active.sound.length > 0 ? "primary" : "neutral"}
                    disabled={disabled}
                    onClick={() => onOpenSheet("sound")}
                  />
                  <ActionRow
                    title={t("feat.playback")}
                    leading={<IconPlayback className="dp-ico" />}
                    subtitle={describe(active.playback, "feat.playback_hint", t)}
                    badgeTone={active.playback.length > 0 ? "primary" : "neutral"}
                    disabled={disabled}
                    onClick={() => onOpenSheet("playback")}
                  />
                </div>
              </section>

              <section class="seg-section">
                <h2 class="sec-overline">{t("feat.sec_interface")}</h2>
                <div class="seg-list">
                  <ActionRow
                    title={t("feat.shorts")}
                    leading={<IconShorts className="dp-ico" />}
                    subtitle={describe(active.shorts, "feat.shorts_hint", t)}
                    badgeTone={active.shorts.length > 0 ? "primary" : "neutral"}
                    disabled={disabled}
                    onClick={() => onOpenSheet("shorts")}
                  />
                  <ActionRow
                    title={t("feat.home_tabs")}
                    leading={<IconLayout className="dp-ico" />}
                    subtitle={describe(active.homeTabs, "feat.home_tabs_hint", t)}
                    badgeTone={active.homeTabs.length > 0 ? "primary" : "neutral"}
                    disabled={disabled}
                    onClick={() => onOpenSheet("homeTabs")}
                  />
                  <ActionRow
                    title={t("feat.clutter")}
                    leading={<IconClean className="dp-ico" />}
                    subtitle={describe(active.clutter, "feat.clutter_hint", t)}
                    badgeTone={active.clutter.length > 0 ? "primary" : "neutral"}
                    disabled={disabled}
                    onClick={() => onOpenSheet("clutter")}
                  />
                </div>
              </section>

              <section class="seg-section">
                <h2 class="sec-overline">{t("feat.sec_smart")}</h2>
                <div class="seg-list">
                  <ActionRow
                    title={t("feat.sponsors_titles")}
                    leading={<IconSkip className="dp-ico" />}
                    subtitle={describe(active.sponsorsTitles, "feat.sponsors_titles_hint", t)}
                    badgeTone={active.sponsorsTitles.length > 0 ? "primary" : "neutral"}
                    disabled={disabled}
                    onClick={() => onOpenSheet("sponsorsTitles")}
                  />
                  <ActionRow
                    title={t("feat.daily_privacy")}
                    leading={<IconLock className="dp-ico" />}
                    subtitle={describe(active.dailyPrivacy, "feat.daily_privacy_hint", t)}
                    badgeTone={active.dailyPrivacy.length > 0 ? "primary" : "neutral"}
                    disabled={disabled}
                    onClick={() => onOpenSheet("dailyPrivacy")}
                  />
                </div>
              </section>
            </>
          ) : (
            <>
              {!config.targets.youtube_music ? (
                <p class="scope-note span-all">{t("music.disabled_note")}</p>
              ) : !ytmInstalled ? (
                <p class="scope-note span-all">{t("music.not_installed_note")}</p>
              ) : null}

              <section class="seg-section">
                <h2 class="sec-overline">{t("music.sec_play")}</h2>
                <div class="seg-list">
                  <SwitchRow
                    title={t("music.audio_only")}
                    checked={config.playback.music_audio_only}
                    disabled={disabled}
                    onChange={(v) => onConfigSet("playback.music_audio_only", v)}
                  />
                  <SwitchRow
                    title={t("music.no_mix")}
                    checked={config.playback.music_no_auto_mix}
                    disabled={disabled}
                    onChange={(v) => onConfigSet("playback.music_no_auto_mix", v)}
                  />
                  <SwitchRow
                    title={t("sound.natural_levels")}
                    subtitle={t("sound.natural_levels_sub")}
                    checked={config.playback.disable_drc_audio}
                    disabled={disabled}
                    onChange={(v) => onConfigSet("playback.disable_drc_audio", v)}
                  />
                </div>
              </section>

              <section class="seg-section">
                <h2 class="sec-overline">{t("music.sec_layout")}</h2>
                <div class="seg-list">
                  <SwitchRow
                    title={t("music.hide_upgrade")}
                    checked={config.feed.hide_music_upgrade_tab}
                    disabled={disabled}
                    onChange={(v) => onConfigSet("feed.hide_music_upgrade_tab", v)}
                  />
                  <SwitchRow
                    title={t("music.hide_samples")}
                    checked={config.feed.hide_music_samples_tab}
                    disabled={disabled}
                    onChange={(v) => onConfigSet("feed.hide_music_samples_tab", v)}
                  />
                  <SwitchRow
                    title={t("music.hide_explore")}
                    checked={config.feed.hide_music_explore_tab}
                    disabled={disabled}
                    onChange={(v) => onConfigSet("feed.hide_music_explore_tab", v)}
                  />
                  <SwitchRow
                    title={t("music.hide_shelves")}
                    checked={config.feed.hide_music_shelves}
                    disabled={disabled}
                    onChange={(v) => onConfigSet("feed.hide_music_shelves", v)}
                  />
                </div>
              </section>

              <section class="seg-section">
                <h2 class="sec-overline">{t("music.sec_extras")}</h2>
                <div class="seg-list">
                  <ActionRow
                    title={t("music.filters_start")}
                    leading={<IconMusic className="dp-ico" />}
                    subtitle={describe(active.musicFilter, "feat.music_filter_hint", t)}
                    badgeTone={active.musicFilter.length > 0 ? "primary" : "neutral"}
                    disabled={disabled}
                    onClick={() => onOpenSheet("musicFilter")}
                  />
                  <ActionRow
                    title={t("music.scrobbling")}
                    leading={<IconAudio className="dp-ico" />}
                    subtitle={describe(active.scrobble, "feat.scrobble_hint", t)}
                    badgeTone={active.scrobble.length > 0 ? "primary" : "neutral"}
                    disabled={disabled}
                    onClick={() => onOpenSheet("scrobble")}
                  />
                </div>
              </section>
            </>
          )}
          </div>
        </>
      )}
    </div>
  );
}

import { useEffect, useId, useState } from "preact/hooks";
import type { TranslateFn } from "../i18n";
import { SEEKBAR_SWATCHES, type StatusResponse, type ThemeMode, type DepurateConfig } from "../types";
import { isValidHexColor } from "../utils";
import { Disclosure } from "./Disclosure";
import { IconCheck, IconEdit, IconRefresh } from "./Icons";
import { SwitchRow } from "./SwitchRow";

interface AppearanceTabProps {
  config: DepurateConfig;
  status: StatusResponse;
  busy: boolean;
  canAct: boolean;
  t: TranslateFn;
  onApplyTheme: (nextTheme: DepurateConfig["theme"]) => void;
  onClearTheme: () => void;
}

function checkInk(hex: string): string {
  if (!isValidHexColor(hex)) return "#ffffff";
  const r = parseInt(hex.slice(1, 3), 16) / 255;
  const g = parseInt(hex.slice(3, 5), 16) / 255;
  const b = parseInt(hex.slice(5, 7), 16) / 255;
  const lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;
  return lum > 0.55 ? "#141c1d" : "#ffffff";
}

export function AppearanceTab({
  config,
  status,
  busy,
  canAct,
  t,
  onApplyTheme,
  onClearTheme
}: AppearanceTabProps) {
  const [mode, setMode] = useState<ThemeMode>(config.theme.mode);
  const [customBg, setCustomBg] = useState(config.theme.custom_bg);
  const [customSurface, setCustomSurface] = useState(config.theme.custom_surface);
  const [seekbarColor, setSeekbarColor] = useState(config.theme.seekbar_color);
  const [hideBtnBg, setHideBtnBg] = useState(config.theme.hide_player_button_bg);
  const [hexError, setHexError] = useState("");
  const [seekbarError, setSeekbarError] = useState("");

  const bgInputId = useId();
  const surfaceInputId = useId();
  const seekbarInputId = useId();

  useEffect(() => {
    setMode(config.theme.mode);
    setCustomBg(config.theme.custom_bg);
    setCustomSurface(config.theme.custom_surface);
    setSeekbarColor(config.theme.seekbar_color);
    setHideBtnBg(config.theme.hide_player_button_bg);
    setHexError("");
    setSeekbarError("");
  }, [
    config.theme.mode,
    config.theme.custom_bg,
    config.theme.custom_surface,
    config.theme.seekbar_color,
    config.theme.hide_player_button_bg
  ]);

  const actionsDisabled = busy || !canAct;

  const presets: { id: ThemeMode; bg: string; surface: string }[] = [
    { id: "stock", bg: "#222222", surface: "#454545" },
    { id: "amoled", bg: "#000000", surface: "#1c1c1c" },
    { id: "material_you", bg: "var(--dp-canvas)", surface: "var(--md-primary)" },
    {
      id: "custom",
      bg: isValidHexColor(customBg) ? customBg : "#000000",
      surface: isValidHexColor(customSurface) ? customSurface : "#1c1c1c"
    }
  ];

  const extrasChangedCount = [
    Boolean(seekbarColor.trim()),
    hideBtnBg
  ].filter(Boolean).length;

  const handleApply = () => {
    let invalid = false;
    if (mode === "custom" && (!isValidHexColor(customBg) || !isValidHexColor(customSurface))) {
      setHexError(t("theme.hex_invalid"));
      invalid = true;
    } else {
      setHexError("");
    }
    const cleanSeekbar = seekbarColor.trim();
    if (cleanSeekbar && !isValidHexColor(cleanSeekbar)) {
      setSeekbarError(t("theme.hex_invalid"));
      invalid = true;
    } else {
      setSeekbarError("");
    }
    if (invalid) return;

    onApplyTheme({
      mode,
      custom_bg: customBg.trim(),
      custom_surface: customSurface.trim(),
      seekbar_color: cleanSeekbar,
      hide_player_button_bg: hideBtnBg
    });
  };

  return (
    <div class="dp-narrow col-stack">
      <section class="seg-section">
        <h2 class="sec-overline">{t("theme.sec_presets")}</h2>
        <div class="preset-card-grid" role="group" aria-label={t("theme.sec_presets")}>
          {presets.map((item) => {
            const selected = mode === item.id;
            return (
              <button
                key={item.id}
                type="button"
                class={`preset-card${selected ? " selected" : ""}`}
                aria-pressed={selected}
                disabled={busy}
                onClick={() => {
                  setMode(item.id);
                  setHexError("");
                }}
              >
                <span class="preset-card-top">
                  <span class="preset-dots" aria-hidden="true">
                    <span class="preset-dot" style={{ background: item.bg }} />
                    <span class="preset-dot" style={{ background: item.surface }} />
                  </span>
                  {selected ? (
                    <span class="preset-check" aria-hidden="true">
                      <IconCheck className="dp-ico-sm" />
                    </span>
                  ) : item.id === "custom" ? (
                    <span class="preset-edit-hint" aria-hidden="true">
                      <IconEdit className="dp-ico-sm" />
                    </span>
                  ) : null}
                </span>
                <span class="preset-card-title">{t(`theme.preset_${item.id}`)}</span>
              </button>
            );
          })}
        </div>
        {status.theme_mode !== mode ? (
          <p class="preset-hint">
            {t("theme.applied_note", { mode: t(`theme.preset_${status.theme_mode}`) })}
          </p>
        ) : null}
      </section>

      {mode === "custom" ? (
        <section class="seg-section">
          <div class="seg-list">
            <div class="seg-row">
              <div class="row-body">
                <label class="sheet-field-lbl" for={bgInputId}>
                  {t("theme.custom_bg")}
                </label>
                <div class="color-field-row">
                  <input
                    type="color"
                    class="color-swatch-input"
                    aria-label={t("theme.custom_bg")}
                    value={isValidHexColor(customBg) ? customBg : "#000000"}
                    onInput={(e) => {
                      setCustomBg((e.currentTarget as HTMLInputElement).value);
                      setHexError("");
                    }}
                  />
                  <div class="hex-input-box">
                    <input
                      id={bgInputId}
                      type="text"
                      class="expressive-input mono"
                      value={customBg}
                      placeholder="#000000"
                      maxLength={7}
                      aria-invalid={hexError ? "true" : undefined}
                      onInput={(e) => {
                        setCustomBg((e.currentTarget as HTMLInputElement).value);
                        setHexError("");
                      }}
                    />
                  </div>
                </div>
              </div>
            </div>

            <div class="seg-row">
              <div class="row-body">
                <label class="sheet-field-lbl" for={surfaceInputId}>
                  {t("theme.custom_surface")}
                </label>
                <div class="color-field-row">
                  <input
                    type="color"
                    class="color-swatch-input"
                    aria-label={t("theme.custom_surface")}
                    value={isValidHexColor(customSurface) ? customSurface : "#121212"}
                    onInput={(e) => {
                      setCustomSurface((e.currentTarget as HTMLInputElement).value);
                      setHexError("");
                    }}
                  />
                  <div class="hex-input-box">
                    <input
                      id={surfaceInputId}
                      type="text"
                      class="expressive-input mono"
                      value={customSurface}
                      placeholder="#121212"
                      maxLength={7}
                      aria-invalid={hexError ? "true" : undefined}
                      onInput={(e) => {
                        setCustomSurface((e.currentTarget as HTMLInputElement).value);
                        setHexError("");
                      }}
                    />
                  </div>
                </div>
                {hexError ? (
                  <p class="field-error" role="alert">
                    {hexError}
                  </p>
                ) : null}
              </div>
            </div>
          </div>
        </section>
      ) : null}

      <div class="m3-split-group" role="group">
        <button
          type="button"
          class="m3-btn m3-btn-filled m3-split-lead"
          disabled={actionsDisabled}
          onClick={handleApply}
        >
          <IconCheck className="dp-ico-sm" />
          <span>{t("theme.apply")}</span>
        </button>
        <button
          type="button"
          class="m3-btn m3-btn-tonal m3-split-trail"
          disabled={actionsDisabled}
          onClick={onClearTheme}
        >
          <IconRefresh className="dp-ico-sm" />
          <span>{t("theme.reset")}</span>
        </button>
      </div>

      <Disclosure label={t("theme.sec_extras")} count={extrasChangedCount}>
        <div class="seg-list">
          <div class="seg-row">
            <div class="row-body">
              <span class="row-title">{t("theme.progress_color")}</span>
              <div class="swatch-row" role="group" aria-label={t("theme.progress_color")}>
                {SEEKBAR_SWATCHES.map((sw) => {
                  const selected = seekbarColor.trim().toLowerCase() === sw.hex.toLowerCase();
                  return (
                    <button
                      key={sw.id}
                      type="button"
                      class={`swatch-btn${selected ? " selected" : ""}`}
                      aria-label={t(`theme.swatch_${sw.id}`)}
                      aria-pressed={selected}
                      disabled={busy}
                      onClick={() => {
                        setSeekbarColor(sw.hex);
                        setSeekbarError("");
                      }}
                    >
                      <span
                        class="swatch-dot"
                        style={{ background: sw.preview, color: checkInk(sw.preview) }}
                        aria-hidden="true"
                      >
                        {selected ? <IconCheck className="dp-ico-sm" /> : null}
                      </span>
                    </button>
                  );
                })}
              </div>

              <div class="color-field-row" style={{ marginTop: "10px" }}>
                <input
                  type="color"
                  class="color-swatch-input"
                  aria-label={t("theme.progress_custom")}
                  value={isValidHexColor(seekbarColor) ? seekbarColor : "#ff0033"}
                  onInput={(e) => {
                    setSeekbarColor((e.currentTarget as HTMLInputElement).value);
                    setSeekbarError("");
                  }}
                />
                <div class="hex-input-box">
                  <label class="sr-only" for={seekbarInputId}>
                    {t("theme.progress_custom")}
                  </label>
                  <input
                    id={seekbarInputId}
                    type="text"
                    class="expressive-input mono"
                    value={seekbarColor}
                    placeholder="#ff0033"
                    maxLength={7}
                    aria-invalid={seekbarError ? "true" : undefined}
                    onInput={(e) => {
                      setSeekbarColor((e.currentTarget as HTMLInputElement).value);
                      setSeekbarError("");
                    }}
                  />
                </div>
              </div>
              {seekbarError ? (
                <p class="field-error" role="alert">
                  {seekbarError}
                </p>
              ) : null}
            </div>
          </div>

          <SwitchRow
            title={t("theme.hide_player_btn_bg")}
            checked={hideBtnBg}
            disabled={busy}
            onChange={(v) => setHideBtnBg(v)}
          />
        </div>
      </Disclosure>
    </div>
  );
}

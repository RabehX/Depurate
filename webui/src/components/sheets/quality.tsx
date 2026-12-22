import { useEffect, useId, useState } from "preact/hooks";
import { countOn, type SwitchItem } from "../../settings";
import { VIDEO_HEIGHT_OPTIONS } from "../../types";
import { Disclosure } from "../Disclosure";
import { M3Slider } from "../M3Slider";
import { Divider, Sheet, Switches, useSheet } from "./controls";

const HEIGHTS = VIDEO_HEIGHT_OPTIONS.filter((h) => h > 0).sort((x, y) => x - y);
// Both sliders share one scale so the same height lines up. 0 means "no bound", so it sits at
// each end: the low end for the minimum and the high end for the maximum.
const SCALE: number[] = [0, ...HEIGHTS, 0];
const LAST = SCALE.length - 1;
// Heights set outside the UI (the CLI accepts any number) land on the nearest step below.
const stepOf = (height: number) => Math.max(1, HEIGHTS.filter((h) => h <= height).length);

const FORMATS: SwitchItem[] = [
  ["playback.disable_av1", "quality.avoid_av1"],
  ["playback.disable_vp9", "quality.avoid_vp9"],
  ["playback.disable_hdr", "quality.no_hdr"]
];

function QualitySlider({ bound }: { bound: "min" | "max" }) {
  const { config, busy, t, set } = useSheet();
  const { min_video_height: min, max_video_height: max } = config.playback;
  const isMax = bound === "max";
  const value = isMax ? max : min;
  const id = useId();
  const hintId = useId();
  const [draft, setDraft] = useState(value);
  useEffect(() => setDraft(value), [value]);

  const text = draft > 0 ? `${draft}p` : t("quality.auto");
  const hint = !isMax && max > 0 ? t("quality.min_hint", { h: max }) : "";
  return (
    <div>
      <div class="quality-head">
        <label class="sheet-field-lbl" for={id}>
          {t(`quality.${bound}`)}
        </label>
        <span class="quality-value">{text}</span>
      </div>
      <M3Slider
        id={id}
        min={0}
        max={LAST}
        value={draft > 0 ? stepOf(draft) : isMax ? LAST : 0}
        floor={isMax ? 1 : 0}
        ticks
        valueText={text}
        describedBy={hint ? hintId : undefined}
        disabled={busy}
        limit={isMax ? LAST : max > 0 ? stepOf(max) : LAST - 1}
        onChange={(step) => setDraft(SCALE[step])}
        onCommit={(step) => {
          if (SCALE[step] !== value) set(`playback.${bound}_video_height`, SCALE[step]);
        }}
      />
      {hint ? (
        <p id={hintId} class="preset-hint">
          {hint}
        </p>
      ) : null}
    </div>
  );
}

export function QualitySheet() {
  const { config, t } = useSheet();
  return (
    <Sheet title="quality.title">
      <div class="linked-card">
        <QualitySlider bound="max" />
        <Divider />
        <QualitySlider bound="min" />
      </div>
      <Switches items={[["playback.spoof_4k_dimensions", "quality.spoof_4k"]]} />
      <Disclosure label={t("action.advanced")} count={countOn(config, FORMATS)}>
        <Switches items={FORMATS} />
      </Disclosure>
    </Sheet>
  );
}

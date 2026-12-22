import { useState } from "preact/hooks";
import { countOn, type SwitchItem } from "../../settings";
import type { LoopMode } from "../../types";
import { formatTimestampMs, parseCount, parseTimestampToMs } from "../../utils";
import { Disclosure } from "../Disclosure";
import {
  Actions,
  Button,
  Choice,
  ChoiceSetting,
  Divider,
  FieldError,
  InlineForm,
  LabeledInput,
  named,
  numbered,
  NumberSetting,
  onSubmit,
  Sheet,
  Switches,
  useDraft,
  useSheet
} from "./controls";

const LOOPS: LoopMode[] = ["off", "video", "ab"];

const MORE: SwitchItem[] = [
  ["playback.reverse_playlist", "playback.reverse_playlist"],
  ["playback.disable_popup_panels", "playback.stop_popups"],
  ["playback.pause_when_muted", "playback.pause_muted"],
  ["playback.remember_live_position", "playback.remember_live"],
  ["feed.hide_autoplay_preview", "playback.hide_autoplay_preview"],
  ["playback.disable_fullscreen_gestures", "playback.no_fs_gestures"],
  ["playback.feed_preview_controls", "playback.feed_preview_ctrl"]
];

interface PlaybackActions {
  onSetSleep: (minutes: number) => void;
  onSetLoop: (mode: LoopMode, startMs: number, endMs: number) => void;
}

function SleepTimer({ onSetSleep }: Pick<PlaybackActions, "onSetSleep">) {
  const { status, t } = useSheet();
  const draft = useDraft({ text: "" });
  return (
    <div class="linked-card">
      <Choice
        label={t("playback.sleep_title")}
        options={numbered(t("playback.sleep_off"), [0, 15, 30, 45, 60], (m) => `${m}m`)}
        value={status.sleep_timer.active ? undefined : 0}
        onSelect={onSetSleep}
      />
      <InlineForm
        draft={draft}
        label={t("playback.sleep_custom")}
        hideLabel
        type="number"
        max={720}
        placeholder={t("playback.sleep_placeholder")}
        action={t("action.apply")}
        onSubmit={(text) => {
          const minutes = text ? parseCount(text, 720) : null;
          if (minutes === null) return draft.fail(t("playback.sleep_invalid"));
          onSetSleep(minutes);
          draft.edit({ text: "" });
        }}
      />
    </div>
  );
}

function Loop({ onSetLoop }: Pick<PlaybackActions, "onSetLoop">) {
  const { config, status, t } = useSheet();
  const { a_ms, b_ms } = status.ab_loop;
  const [mode, setMode] = useState(status.ab_loop.mode);
  const part = useDraft({
    start: a_ms > 0 ? formatTimestampMs(a_ms) : "0:10",
    end: b_ms > 0 ? formatTimestampMs(b_ms) : "0:30"
  });

  const pick = (next: LoopMode) => {
    setMode(next);
    part.edit({});
    if (next !== "ab") onSetLoop(next, 0, 0);
  };
  const savePart = () => {
    const start = parseTimestampToMs(part.values.start);
    const end = parseTimestampToMs(part.values.end);
    if (start === null || end === null || end <= start) return part.fail(t("playback.loop_invalid"));
    onSetLoop("ab", start, end);
  };

  return (
    <div class="linked-card">
      <Choice
        look="connected"
        label={t("playback.loop_title")}
        options={named(t, "playback.loop_", LOOPS)}
        value={mode}
        onSelect={pick}
      />
      {mode === "ab" ? (
        <form noValidate onSubmit={onSubmit(savePart)}>
          <div class="time-grid">
            <LabeledInput draft={part} name="start" label={t("playback.loop_start")} placeholder="0:10" />
            <LabeledInput draft={part} name="end" label={t("playback.loop_end")} placeholder="0:30" />
          </div>
          <FieldError text={part.error} />
          <Actions>
            <Button look="filled">{t("action.apply")}</Button>
          </Actions>
        </form>
      ) : null}
      {mode !== "off" || config.playback.loop_count > 0 ? (
        <>
          <Divider />
          <NumberSetting
            path="playback.loop_count"
            label={t("playback.loop_count")}
            options={numbered(t("playback.loop_forever"), [0, 2, 3, 5, 10])}
            max={100}
            placeholder={t("playback.loop_count_placeholder")}
            invalid={t("playback.loop_count_invalid")}
          />
        </>
      ) : null}
    </div>
  );
}

function AppVersion() {
  const { config, t, set } = useSheet();
  const draft = useDraft({ text: config.playback.spoof_app_version });
  return (
    <InlineForm
      draft={draft}
      label={t("playback.spoof_ver")}
      hint={t("playback.spoof_ver_hint")}
      maxLength={24}
      placeholder={t("playback.spoof_ver_placeholder")}
      action={t("action.save")}
      onSubmit={(text) => {
        draft.edit({ text });
        set("playback.spoof_app_version", text);
      }}
    />
  );
}

export function PlaybackSheet({ onSetSleep, onSetLoop }: PlaybackActions) {
  const { config, t } = useSheet();
  const { playback_buffer_ms, spoof_app_version, autoplay_mix_limit, loop_count } = config.playback;
  const count = countOn(
    config,
    MORE,
    playback_buffer_ms > 0,
    spoof_app_version !== "",
    autoplay_mix_limit > 0,
    loop_count > 0
  );
  return (
    <Sheet title="playback.title">
      <Switches
        items={[
          ["playback.disable_autoplay", "playback.no_autoplay", "playback.no_autoplay_sub"],
          ["playback.skip_content_warning", "playback.skip_warnings"],
          ["playback.disable_continue_watching", "playback.stop_still_watching"]
        ]}
      />
      <SleepTimer onSetSleep={onSetSleep} />
      <Loop onSetLoop={onSetLoop} />
      <Disclosure label={t("action.advanced")} count={count}>
        <Switches items={MORE} />
        <NumberSetting
          path="playback.autoplay_mix_limit"
          label={t("playback.mix_limit")}
          options={numbered(t("playback.mix_unlimited"), [0, 3, 5, 10])}
          max={100}
          placeholder={t("playback.mix_placeholder")}
          invalid={t("playback.mix_invalid")}
        />
        <ChoiceSetting
          path="playback.playback_buffer_ms"
          label={t("playback.buffer")}
          options={numbered(t("playback.buffer_auto"), [0, 15000, 30000, 60000, 120000], (ms) => `${ms / 1000}s`)}
        />
        <AppVersion />
      </Disclosure>
    </Sheet>
  );
}

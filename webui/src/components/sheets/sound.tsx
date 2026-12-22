import { useId } from "preact/hooks";
import { countOn, type SwitchItem } from "../../settings";
import { Disclosure } from "../Disclosure";
import { Button, Choice, Divider, named, onSubmit, Sheet, Switches, TextInput, useDraft, useSheet } from "./controls";

const LANGUAGES = ["auto", "ar", "en", "fr", "es"] as const;
const LEVELS: SwitchItem[] = [["playback.disable_drc_audio", "sound.natural_levels", "sound.natural_levels_sub"]];

type Slot = "preferred" | "secondary";

function CaptionLanguages() {
  const { config, t, set } = useSheet();
  const ids = { preferred: useId(), secondary: useId() };
  const draft = useDraft<Slot>({
    preferred: config.playback.preferred_caption_lang,
    secondary: config.playback.secondary_caption_lang
  });

  const save = (picked: Partial<Record<Slot, string>> = {}) => {
    draft.edit(picked);
    const { preferred, secondary } = { ...draft.values, ...picked };
    set("playback.preferred_caption_lang", preferred.trim());
    set("playback.secondary_caption_lang", secondary.trim());
  };

  const field = (slot: Slot, title: string) => (
    <Choice
      label={t(title)}
      labelFor={ids[slot]}
      options={named(t, "sound.lang_", LANGUAGES)}
      value={draft.values[slot].trim().toLowerCase() || "auto"}
      onSelect={(code) => save({ [slot]: code === "auto" ? "" : code })}
    >
      <div style={{ marginTop: "8px" }}>
        <TextInput draft={draft} name={slot} id={ids[slot]} maxLength={12} placeholder={t("sound.custom_code")} />
      </div>
    </Choice>
  );

  return (
    <form noValidate onSubmit={onSubmit(() => save())} class="linked-card">
      {field("preferred", "sound.pref_lang")}
      <Divider />
      {field("secondary", "sound.sec_lang")}
      <div class="sheet-actions">
        <Button look="filled">{t("action.save")}</Button>
      </div>
    </form>
  );
}

export function SoundSheet() {
  const { config, t } = useSheet();
  return (
    <Sheet title="sound.title">
      <Switches
        items={[
          ["playback.force_original_audio", "sound.original_voice", "sound.original_voice_sub"],
          ["playback.disable_auto_captions", "sound.no_auto_subs"]
        ]}
      />
      <CaptionLanguages />
      <Disclosure label={t("action.advanced")} count={countOn(config, LEVELS)}>
        <Switches items={LEVELS} />
      </Disclosure>
    </Sheet>
  );
}

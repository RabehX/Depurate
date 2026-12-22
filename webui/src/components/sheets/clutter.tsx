import { countOn, readSetting, type PathOf, type SwitchItem } from "../../settings";
import { isValidFocusSchedule, parseCount, splitList } from "../../utils";
import { Disclosure } from "../Disclosure";
import {
  Actions,
  Button,
  ChoiceSetting,
  FieldError,
  InlineForm,
  LabeledInput,
  numbered,
  onSubmit,
  Section,
  Sheet,
  Switches,
  useDraft,
  useSheet
} from "./controls";

const MAIN: SwitchItem[] = [
  ["feed.hide_feed_ads", "clutter.feed_ads"],
  ["feed.hide_premium_promos", "clutter.premium"],
  ["feed.hide_community_posts", "clutter.posts"],
  ["feed.hide_mixes", "clutter.mixes"],
  ["feed.hide_endscreen_cards", "clutter.endscreen"],
  ["feed.hide_comments", "clutter.comments"]
];

const MORE: SwitchItem[] = [
  ["feed.hide_merch_shopping", "clutter.merch_shopping"],
  ["feed.hide_info_panels", "clutter.info_panels"],
  ["feed.hide_playables", "clutter.playables"],
  ["feed.hide_movies_news", "clutter.movies_news"],
  ["feed.hide_members_only", "clutter.members"],
  ["feed.hide_live_streams", "clutter.live_streams"],
  ["feed.hide_filter_bar", "clutter.filter_bar"],
  ["feed.hide_horizontal_shelves", "clutter.horizontal_shelves"],
  ["feed.hide_channel_watermark", "clutter.watermark"],
  ["feed.hide_info_cards", "clutter.infocards"],
  ["feed.hide_related_videos", "clutter.related"],
  ["feed.hide_live_chat", "clutter.live_chat"],
  ["feed.hide_comments_preview", "clutter.comments_preview"],
  ["feed.hide_comments_clutter", "clutter.comments_clutter"],
  ["feed.hide_description_clutter", "clutter.description_clutter"],
  ["feed.hide_join_button", "clutter.join_button"],
  ["feed.disable_tv_signin_popup", "clutter.tv_signin"]
];

const BUTTONS: SwitchItem[] = [
  ["feed.hide_action_remix", "clutter.btn_remix"],
  ["feed.hide_action_clip", "clutter.btn_clip"],
  ["feed.hide_action_thanks", "clutter.btn_thanks"],
  ["feed.hide_action_download", "clutter.btn_download"],
  ["feed.hide_action_save", "clutter.btn_save"],
  ["feed.hide_action_share", "clutter.btn_share"],
  ["feed.hide_action_ask", "clutter.btn_ask"],
  ["feed.hide_action_hype", "clutter.btn_hype"]
];

interface WordListProps {
  path: PathOf<string[]>;
  label: string;
  hint?: string;
  placeholder: string;
  mono?: boolean;
}

/** A list typed as text with commas. */
function WordList({ path, label, hint, placeholder, mono = false }: WordListProps) {
  const { config, t, set } = useSheet();
  const words = readSetting<string[]>(config, path);
  const draft = useDraft({ text: words.join(", ") });
  return (
    <InlineForm
      draft={draft}
      label={t(label)}
      count={words.length}
      hint={hint && t(hint)}
      placeholder={t(placeholder)}
      mono={mono}
      action={t("action.save")}
      onSubmit={(text) => {
        const list = splitList(text);
        draft.edit({ text: list.join(", ") });
        set(path, list);
      }}
    />
  );
}

function VideoLength() {
  const { config, t, set } = useSheet();
  const { min_video_duration_min, max_video_duration_min } = config.feed;
  const draft = useDraft({ min: String(min_video_duration_min || ""), max: String(max_video_duration_min || "") });
  const save = () => {
    const min = parseCount(draft.values.min, 600);
    const max = parseCount(draft.values.max, 600);
    if (min === null || max === null || (max > 0 && max < min)) return draft.fail(t("clutter.duration_invalid"));
    set("feed.min_video_duration_min", min);
    set("feed.max_video_duration_min", max);
  };
  return (
    <form noValidate onSubmit={onSubmit(save)}>
      <span class="sheet-field-lbl">{t("clutter.sec_duration")}</span>
      <div class="time-grid">
        <LabeledInput draft={draft} name="min" type="number" max={600} label={t("clutter.duration_min")} placeholder="0" />
        <LabeledInput draft={draft} name="max" type="number" max={600} label={t("clutter.duration_max")} placeholder="0" />
      </div>
      <FieldError text={draft.error} />
      <Actions>
        <Button look="tonal-accent">{t("action.save")}</Button>
      </Actions>
    </form>
  );
}

function FocusSchedule() {
  const { config, t, set } = useSheet();
  const draft = useDraft({ text: config.feed.focus_schedule });
  const save = (text: string) => {
    if (!isValidFocusSchedule(text)) return draft.fail(t("clutter.focus_schedule_invalid"));
    draft.edit({ text });
    set("feed.focus_schedule", text);
  };
  return (
    <InlineForm
      draft={draft}
      label={t("clutter.sec_focus_schedule")}
      maxLength={11}
      placeholder={t("clutter.focus_schedule_placeholder")}
      action={t("action.save")}
      onSubmit={save}
    >
      {config.feed.focus_schedule ? (
        <Actions>
          <Button look="tonal" onClick={() => save("")}>
            {t("action.turn_off")}
          </Button>
        </Actions>
      ) : null}
    </InlineForm>
  );
}

export function ClutterSheet() {
  const { config, t } = useSheet();
  const { feed } = config;
  const count = countOn(
    config,
    [...MORE, ...BUTTONS],
    feed.hide_watched_threshold > 0,
    feed.min_video_duration_min > 0 || feed.max_video_duration_min > 0,
    feed.custom_filters.length > 0,
    feed.focus_schedule !== ""
  );
  return (
    <Sheet title="clutter.title">
      <Switches items={MAIN} />
      <WordList path="feed.blocked_keywords" label="clutter.sec_keywords" placeholder="clutter.keywords_placeholder" />
      <Disclosure label={t("action.more_options")} count={count}>
        <Section title={t("clutter.sec_feed")}>
          <Switches items={MORE} />
        </Section>
        <Section title={t("clutter.sec_buttons")}>
          <Switches items={BUTTONS} />
        </Section>
        <ChoiceSetting
          path="feed.hide_watched_threshold"
          label={t("clutter.sec_watched")}
          options={numbered(t("clutter.watched_off"), [0, 50, 80, 95], (percent) => `${percent}%`)}
        />
        <VideoLength />
        <WordList
          path="feed.custom_filters"
          label="clutter.sec_custom_filters"
          hint="clutter.custom_filters_hint"
          placeholder="clutter.custom_filters_placeholder"
          mono
        />
        <FocusSchedule />
      </Disclosure>
    </Sheet>
  );
}

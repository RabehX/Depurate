import type { SwitchItem } from "../../settings";
import { SPONSORBLOCK_CATEGORIES, type DeArrowThumbMode, type UsernameDisplayMode } from "../../types";
import { Disclosure } from "../Disclosure";
import {
  Choice,
  ChoiceSetting,
  ListUpdate,
  MarkRow,
  named,
  numbered,
  RadioList,
  Section,
  Sheet,
  Switches,
  useSheet
} from "./controls";

const USERNAMES: UsernameDisplayMode[] = ["off", "channel_name", "name_and_handle", "handle_and_name"];
const THUMBNAILS: DeArrowThumbMode[] = ["off", "dearrow", "video_frame"];
const HIGHLIGHT: SwitchItem[] = [
  ["integrations.sponsorblock_jump_highlight", "smart.sb_highlight", "smart.sb_highlight_sub"]
];

function Segments() {
  const { config, busy, t, set } = useSheet();
  const chosen = config.integrations.sponsorblock_categories;
  const toggle = (name: string) =>
    set(
      "integrations.sponsorblock_categories",
      chosen.includes(name) ? chosen.filter((other) => other !== name) : [...chosen, name]
    );
  return (
    <Disclosure label={t("smart.sec_sponsors")} count={chosen.length}>
      <Switches items={HIGHLIGHT}>
        {SPONSORBLOCK_CATEGORIES.map((name) => (
          <MarkRow
            key={name}
            kind="checkbox"
            title={t(`smart.sb_${name}`)}
            checked={chosen.includes(name)}
            disabled={busy}
            onClick={() => toggle(name)}
          />
        ))}
      </Switches>
      <ChoiceSetting
        path="integrations.sponsorblock_min_duration_s"
        label={t("smart.sb_min_dur")}
        options={numbered(t("smart.sb_min_dur_off"), [0, 2, 5, 10], (s) => `${s}s`)}
      />
    </Disclosure>
  );
}

export function SponsorsTitlesSheet({ updating, onUpdate }: { updating: boolean; onUpdate: () => void }) {
  const { config, status, busy, t, set } = useSheet();
  const { integrations } = config;
  const thumbnails =
    integrations.dearrow_thumbnail_mode === "off" && integrations.dearrow_thumbnails
      ? "dearrow"
      : integrations.dearrow_thumbnail_mode;
  const count = [
    thumbnails !== "off",
    integrations.return_youtube_username !== "off",
    integrations.ai_channel_filter
  ].filter(Boolean).length;
  return (
    <Sheet title="smart.title">
      <Switches
        items={[
          ["integrations.sponsorblock", "smart.sb_enable"],
          ["integrations.ryd", "smart.ryd"],
          ["integrations.dearrow", "smart.dearrow"],
          ["integrations.restore_original_titles", "smart.original_titles"]
        ]}
      />
      <Segments />
      <Disclosure label={t("action.advanced")} count={count}>
        <Choice
          look="connected"
          label={t("smart.dearrow_thumb_mode")}
          options={named(t, "smart.dearrow_thumb_", THUMBNAILS)}
          value={thumbnails}
          onSelect={(mode) => {
            set("integrations.dearrow_thumbnail_mode", mode);
            set("integrations.dearrow_thumbnails", mode === "dearrow");
          }}
        />
        <Section title={t("smart.username_label")}>
          <RadioList
            label={t("smart.username_label")}
            options={named(t, "smart.username_", USERNAMES)}
            value={integrations.return_youtube_username}
            disabled={busy}
            onSelect={(mode) => set("integrations.return_youtube_username", mode)}
          />
        </Section>
        <Section title={t("smart.sec_ai")}>
          <Switches
            items={[
              ["integrations.ai_channel_filter", "smart.ai_enable"],
              ["integrations.ai_filter_warnlist", "smart.ai_warnlist"]
            ]}
          />
          <ListUpdate
            label={t("smart.ai_cached")}
            entries={status.stats.ai_list_entries}
            updating={updating}
            onUpdate={onUpdate}
          />
        </Section>
      </Disclosure>
    </Sheet>
  );
}

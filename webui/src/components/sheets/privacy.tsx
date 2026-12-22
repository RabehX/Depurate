import { countOn, type SwitchItem } from "../../settings";
import { Disclosure } from "../Disclosure";
import { IconTrash } from "../Icons";
import {
  Button,
  Divider,
  InlineForm,
  numbered,
  NumberSetting,
  Section,
  Sheet,
  Switches,
  useDraft,
  useSheet
} from "./controls";

const MORE: SwitchItem[] = [
  ["privacy.disable_post_history", "privacy.stop_post_history"],
  ["privacy.bypass_image_region", "privacy.fix_images"]
];

function DailyLimit({ onReset }: { onReset: () => void }) {
  const { config, status, t } = useSheet();
  const limit = config.feed.daily_video_limit;
  const watched = status.stats.daily_videos_today;
  return (
    <div class="linked-card">
      <div class="diag-line">
        <div class="row-body">
          <span class="row-sub">{t("privacy.watched_today")}</span>
          <span class="row-title mono">
            {limit > 0 ? `${watched} / ${limit}` : `${watched} (${t("privacy.no_limit")})`}
          </span>
        </div>
        <Button look="tonal-accent" onClick={onReset}>
          {t("action.reset")}
        </Button>
      </div>
      <Divider />
      <NumberSetting
        path="feed.daily_video_limit"
        label={t("privacy.sec_daily")}
        options={numbered(t("privacy.off"), [0, 5, 10, 20, 30])}
        max={500}
        placeholder={t("privacy.custom_placeholder")}
        invalid={t("privacy.custom_invalid")}
        required
      />
    </div>
  );
}

function ChannelWhitelist() {
  const { config, busy, t, set } = useSheet();
  const channels = config.privacy.channel_whitelist;
  const draft = useDraft({ text: "" });
  const save = (list: string[]) => set("privacy.channel_whitelist", list);
  const add = (channel: string) => {
    if (!channel || /\s/.test(channel)) return draft.fail(t("privacy.whitelist_invalid"));
    if (!channels.includes(channel)) save([...channels, channel]);
    draft.edit({ text: "" });
  };
  return (
    <Section title={t("privacy.sec_whitelist")}>
      <p class="field-hint">{t("privacy.whitelist_hint")}</p>
      <InlineForm
        draft={draft}
        label={t("privacy.whitelist_label")}
        hideLabel
        placeholder={t("privacy.whitelist_placeholder")}
        action={t("action.add")}
        onSubmit={add}
      />
      <div class={channels.length === 0 ? "empty-box" : "seg-list"} style={{ marginTop: "8px" }}>
        {channels.length === 0 ? t("privacy.whitelist_empty") : null}
        {channels.map((channel) => (
          <div key={channel} class="seg-row">
            <span class="row-body">
              <span class="row-title mono">{channel}</span>
            </span>
            <button
              type="button"
              class="m3-icon-btn ghost"
              aria-label={`${t("action.remove")} ${channel}`}
              disabled={busy}
              onClick={() => save(channels.filter((other) => other !== channel))}
            >
              <IconTrash className="dp-ico-sm" />
            </button>
          </div>
        ))}
      </div>
    </Section>
  );
}

export function DailyPrivacySheet({ onReset }: { onReset: () => void }) {
  const { config, t } = useSheet();
  return (
    <Sheet title="privacy.title">
      <DailyLimit onReset={onReset} />
      <Section title={t("privacy.sec_privacy")}>
        <Switches
          items={[
            ["privacy.ghost_mode", "privacy.private_view"],
            ["privacy.sanitize_share_links", "privacy.clean_links"],
            ["privacy.bypass_link_redirects", "privacy.direct_links"]
          ]}
        />
      </Section>
      <Disclosure
        label={t("action.advanced")}
        count={countOn(config, MORE, config.privacy.channel_whitelist.length > 0)}
      >
        <Switches items={MORE} />
        <ChannelWhitelist />
      </Disclosure>
    </Sheet>
  );
}

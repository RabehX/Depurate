import { countOn, type SwitchItem } from "../../settings";
import type { FormFactor, StartPage } from "../../types";
import { Disclosure } from "../Disclosure";
import { ChoiceSetting, named, Section, Sheet, Switches, useSheet } from "./controls";

const START_PAGES: StartPage[] = ["home", "subscriptions", "library", "history", "watch_later"];
const LAYOUTS: FormFactor[] = ["default", "phone", "tablet", "automotive"];
const LIVE: SwitchItem[] = [["feed.open_live_avatar_channel", "hometabs.live_avatar", "hometabs.live_avatar_sub"]];

export function ShortsSheet() {
  return (
    <Sheet title="shorts.title">
      <Switches
        items={[
          ["feed.hide_shorts_tab", "shorts.hide_tab"],
          ["feed.hide_shorts_shelves", "shorts.hide_feeds"],
          ["playback.open_shorts_in_player", "shorts.open_normal"],
          ["feed.hide_shorts_clutter", "shorts.hide_clutter"]
        ]}
      />
    </Sheet>
  );
}

export function HomeTabsSheet() {
  const { config, t } = useSheet();
  return (
    <Sheet title="hometabs.title">
      <ChoiceSetting
        path="feed.start_page"
        label={t("hometabs.start_page")}
        options={named(t, "hometabs.start_", START_PAGES)}
      />
      <Section title={t("hometabs.tabs_label")}>
        <Switches
          items={[
            ["feed.hide_create_button", "hometabs.hide_create"],
            ["feed.hide_subscriptions_tab", "hometabs.hide_subs"],
            ["feed.hide_you_tab", "hometabs.hide_you"]
          ]}
        />
      </Section>
      <Disclosure label={t("action.advanced")} count={countOn(config, LIVE, config.feed.form_factor !== "default")}>
        <ChoiceSetting
          look="connected"
          path="feed.form_factor"
          label={t("hometabs.layout")}
          options={named(t, "hometabs.layout_", LAYOUTS)}
        />
        <Switches items={LIVE} />
      </Disclosure>
    </Sheet>
  );
}

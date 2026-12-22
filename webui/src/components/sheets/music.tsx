import { useId } from "preact/hooks";
import type { MusicStartPage } from "../../types";
import { Disclosure } from "../Disclosure";
import {
  Actions,
  Button,
  ChoiceSetting,
  ListUpdate,
  named,
  numbered,
  NumberSetting,
  onSubmit,
  Sheet,
  Switches,
  TextInput,
  useDraft,
  useSheet
} from "./controls";

const START_PAGES: MusicStartPage[] = ["home", "explore", "library", "liked"];

export function MusicFilterSheet({ updating, onUpdate }: { updating: boolean; onUpdate: () => void }) {
  const { config, status, t } = useSheet();
  return (
    <Sheet title="music.filters_start">
      <ChoiceSetting
        path="feed.music_start_page"
        label={t("hometabs.start_page")}
        options={named(t, "hometabs.start_", START_PAGES)}
      />
      <div>
        <Switches items={[["integrations.ai_artist_filter", "music.ai_artists", "music.ai_artists_sub"]]} />
        <ListUpdate
          label={t("music.ai_artists_cached")}
          entries={status.stats.ai_artists_entries}
          updating={updating}
          onUpdate={onUpdate}
        />
      </div>
      <Disclosure label={t("action.advanced")} count={config.integrations.queue_likes_min > 0 ? 1 : 0}>
        <NumberSetting
          path="integrations.queue_likes_min"
          label={t("smart.queue_likes")}
          options={numbered(t("smart.queue_likes_off"), [0, 100, 500, 1000, 5000], (n) => n.toLocaleString())}
          max={10_000_000}
          placeholder={t("smart.queue_likes_placeholder")}
          invalid={t("smart.queue_likes_invalid")}
        />
      </Disclosure>
    </Sheet>
  );
}

interface AccountProps<Name extends string> {
  /** Setting names under `integrations`, with the label of each field. */
  fields: Record<Name, string>;
  title: string;
  saved: string;
  clear: string;
}

/** The keys of a scrobbling service. It counts as connected once all of them are saved. */
function Account<Name extends "listenbrainz_token" | "lastfm_api_key" | "lastfm_api_secret" | "lastfm_session_key">(
  props: AccountProps<Name>
) {
  const { config, t, set } = useSheet();
  const id = useId();
  const names = Object.keys(props.fields) as Name[];
  const draft = useDraft(
    Object.fromEntries(names.map((name) => [name, config.integrations[name]])) as Record<Name, string>
  );
  const connected = names.every((name) => config.integrations[name] !== "");
  const save = (textOf: (name: Name) => string) => {
    draft.edit(Object.fromEntries(names.map((name) => [name, textOf(name)])) as Record<Name, string>);
    names.forEach((name) => set(`integrations.${name}`, textOf(name)));
  };
  return (
    <form noValidate onSubmit={onSubmit(() => save((name) => draft.values[name].trim()))}>
      <div class="diag-line">
        <span class="sheet-field-lbl">{t(props.title)}</span>
        {connected ? <span class="row-value">{t(props.saved)}</span> : null}
      </div>
      <div class="col-stack" style={{ gap: "8px" }}>
        {names.map((name) => (
          <div key={name}>
            <label class="sr-only" for={`${id}-${name}`}>
              {t(props.fields[name])}
            </label>
            <TextInput
              draft={draft}
              name={name}
              id={`${id}-${name}`}
              type="password"
              placeholder={t(props.fields[name])}
            />
          </div>
        ))}
      </div>
      <Actions>
        {connected ? (
          <Button look="tonal" onClick={() => save(() => "")}>
            {t(props.clear)}
          </Button>
        ) : null}
        <Button look="filled">{t("action.save")}</Button>
      </Actions>
    </form>
  );
}

export function ScrobbleSheet() {
  return (
    <Sheet title="music.scrobbling">
      <Account
        fields={{ listenbrainz_token: "smart.listenbrainz_placeholder" }}
        title="smart.listenbrainz"
        saved="smart.listenbrainz_saved"
        clear="smart.listenbrainz_clear"
      />
      <div class="sheet-block">
        <Account
          fields={{
            lastfm_api_key: "smart.lastfm_key",
            lastfm_api_secret: "smart.lastfm_secret",
            lastfm_session_key: "smart.lastfm_session"
          }}
          title="smart.lastfm"
          saved="smart.lastfm_saved"
          clear="smart.lastfm_clear"
        />
      </div>
    </Sheet>
  );
}

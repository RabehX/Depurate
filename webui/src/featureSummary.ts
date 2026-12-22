import type { TranslateFn } from "./i18n";
import type { DepurateConfig, StatusResponse } from "./types";

type Entry = [enabled: boolean, label: string];

const MAX_NAMED = 2;

const CLUTTER_LABELS: [key: keyof DepurateConfig["feed"], label: string][] = [
  ["hide_comments", "clutter.comments"],
  ["hide_related_videos", "clutter.related"],
  ["hide_community_posts", "clutter.posts"],
  ["hide_mixes", "clutter.mixes"],
  ["hide_live_streams", "clutter.live_streams"],
  ["hide_live_chat", "clutter.live_chat"],
  ["hide_feed_ads", "clutter.feed_ads"],
  ["hide_premium_promos", "clutter.premium"],
  ["hide_endscreen_cards", "clutter.endscreen"],
  ["hide_info_cards", "clutter.infocards"],
  ["hide_merch_shopping", "clutter.merch_shopping"],
  ["hide_info_panels", "clutter.info_panels"],
  ["hide_playables", "clutter.playables"],
  ["hide_movies_news", "clutter.movies_news"],
  ["hide_members_only", "clutter.members"],
  ["hide_filter_bar", "clutter.filter_bar"],
  ["hide_horizontal_shelves", "clutter.horizontal_shelves"],
  ["hide_channel_watermark", "clutter.watermark"],
  ["hide_comments_preview", "clutter.comments_preview"],
  ["hide_comments_clutter", "clutter.comments_clutter"],
  ["hide_description_clutter", "clutter.description_clutter"],
  ["hide_join_button", "clutter.join_button"],
  ["disable_tv_signin_popup", "clutter.tv_signin"],
  ["hide_action_remix", "clutter.btn_remix"],
  ["hide_action_clip", "clutter.btn_clip"],
  ["hide_action_thanks", "clutter.btn_thanks"],
  ["hide_action_download", "clutter.btn_download"],
  ["hide_action_save", "clutter.btn_save"],
  ["hide_action_share", "clutter.btn_share"],
  ["hide_action_ask", "clutter.btn_ask"],
  ["hide_action_hype", "clutter.btn_hype"]
];

const enabledLabels = (entries: Entry[]): string[] =>
  entries.filter(([enabled]) => enabled).map(([, label]) => label);

/** Names the first settings that are on, or falls back to a hint about what the sheet holds. */
export function describe(active: string[], hintKey: string, t: TranslateFn): string {
  if (active.length === 0) return t(hintKey);
  const named = active.slice(0, MAX_NAMED).join(" · ");
  const rest = active.length - MAX_NAMED;
  return rest > 0 ? `${named} ${t("feat.more", { n: rest }).replaceAll(" ", "\u00a0")}` : named;
}

/** Settings that are on in each feature sheet, with deliberate choices listed before defaults. */
export function activeSettings(config: DepurateConfig, status: StatusResponse, t: TranslateFn) {
  const { playback: p, feed: f, integrations: i, privacy: v } = config;
  const pair = (titleKey: string, value: string) => `${t(titleKey)}: ${value}`;

  return {
    quality: enabledLabels([
      [p.max_video_height > 0, t("quality.sum_max", { h: p.max_video_height })],
      [p.min_video_height > 0, t("quality.sum_min", { h: p.min_video_height })],
      [p.spoof_4k_dimensions, t("quality.spoof_4k")],
      [p.disable_av1, t("quality.sum_no_av1")],
      [p.disable_vp9, t("quality.sum_no_vp9")],
      [p.disable_hdr, t("quality.sum_no_hdr")]
    ]),
    sound: enabledLabels([
      [Boolean(p.preferred_caption_lang), pair("sound.sum_subs", p.preferred_caption_lang.toUpperCase())],
      [p.disable_auto_captions, t("sound.no_auto_subs")],
      [p.disable_drc_audio, t("sound.natural_levels")],
      [p.force_original_audio, t("sound.original_voice")]
    ]),
    playback: enabledLabels([
      [status.sleep_timer.active, t("playback.sleep_title")],
      [status.ab_loop.active, t("playback.loop_title")],
      [p.disable_autoplay, t("playback.no_autoplay")],
      [p.loop_count > 0, pair("playback.loop_count", String(p.loop_count))],
      [p.reverse_playlist, t("playback.reverse_playlist")],
      [p.disable_popup_panels, t("playback.stop_popups")],
      [p.pause_when_muted, t("playback.pause_muted")],
      [p.remember_live_position, t("playback.remember_live")],
      [f.hide_autoplay_preview, t("playback.hide_autoplay_preview")],
      [p.disable_fullscreen_gestures, t("playback.no_fs_gestures")],
      [p.feed_preview_controls, t("playback.feed_preview_ctrl")],
      [p.autoplay_mix_limit > 0, pair("playback.mix_limit", String(p.autoplay_mix_limit))],
      [p.playback_buffer_ms > 0, pair("playback.buffer", `${p.playback_buffer_ms / 1000}s`)],
      [Boolean(p.spoof_app_version), t("playback.spoof_ver")],
      [p.skip_content_warning, t("playback.skip_warnings")],
      [p.disable_continue_watching, t("playback.stop_still_watching")]
    ]),
    shorts: enabledLabels([
      [p.open_shorts_in_player, t("shorts.open_normal")],
      [f.hide_shorts_tab, t("shorts.hide_tab")],
      [f.hide_shorts_shelves, t("shorts.hide_feeds")],
      [f.hide_shorts_clutter, t("shorts.hide_clutter")]
    ]),
    homeTabs: enabledLabels([
      [f.start_page !== "home", pair("hometabs.start_page", t(`hometabs.start_${f.start_page}`))],
      [f.hide_create_button, t("hometabs.hide_create")],
      [f.hide_subscriptions_tab, t("hometabs.hide_subs")],
      [f.hide_you_tab, t("hometabs.hide_you")],
      [f.form_factor !== "default", pair("hometabs.layout", t(`hometabs.layout_${f.form_factor}`))],
      [f.open_live_avatar_channel, t("hometabs.live_avatar")]
    ]),
    clutter: enabledLabels([
      [Boolean(f.focus_schedule), t("clutter.sec_focus_schedule")],
      [f.blocked_keywords.length > 0, t("clutter.sec_keywords")],
      [f.hide_watched_threshold > 0, t("clutter.sec_watched")],
      [f.min_video_duration_min > 0 || f.max_video_duration_min > 0, t("clutter.sec_duration")],
      [f.custom_filters.length > 0, t("clutter.sec_custom_filters")],
      ...CLUTTER_LABELS.map(([key, label]): Entry => [Boolean(f[key]), t(label)])
    ]),
    sponsorsTitles: enabledLabels([
      [i.sponsorblock, t("smart.sb_enable")],
      [i.ryd, t("smart.ryd")],
      [i.dearrow, t("smart.dearrow")],
      [i.dearrow_thumbnails || i.dearrow_thumbnail_mode !== "off", t("smart.dearrow_thumb_mode")],
      [i.restore_original_titles, t("smart.original_titles")],
      [i.sponsorblock_jump_highlight, t("smart.sb_highlight")],
      [i.return_youtube_username !== "off", t("smart.username_label")],
      [i.ai_channel_filter, t("smart.ai_enable")]
    ]),
    dailyPrivacy: enabledLabels([
      [
        f.daily_video_limit > 0,
        t("privacy.sum_daily", { used: status.stats.daily_videos_today, limit: f.daily_video_limit })
      ],
      [v.ghost_mode, t("privacy.private_view")],
      [v.channel_whitelist.length > 0, t("privacy.sec_whitelist")],
      [v.disable_post_history, t("privacy.stop_post_history")],
      [v.bypass_image_region, t("privacy.fix_images")],
      [v.sanitize_share_links, t("privacy.clean_links")],
      [v.bypass_link_redirects, t("privacy.direct_links")]
    ]),
    musicFilter: enabledLabels([
      [f.music_start_page !== "home", pair("hometabs.start_page", t(`hometabs.start_${f.music_start_page}`))],
      [i.ai_artist_filter, t("music.ai_artists")],
      [i.queue_likes_min > 0, pair("smart.queue_likes", String(i.queue_likes_min))]
    ]),
    scrobble: enabledLabels([
      [Boolean(i.listenbrainz_token), "ListenBrainz"],
      [Boolean(i.lastfm_api_key && i.lastfm_api_secret && i.lastfm_session_key), "Last.fm"]
    ])
  };
}

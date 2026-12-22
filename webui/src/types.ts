import defaults from "./defaults.json";

export type EngineState = "active" | "paused" | "unrouted" | "offline" | "safe_mode";
export type PresetMode = "normal" | "focus" | "radio";
export type ThemeMode = "stock" | "amoled" | "material_you" | "custom";
export type LoopMode = "off" | "video" | "ab";
export type UiTheme = "auto" | "light" | "dark";
export type LangCode = "en" | "ar";
export type StartPage = "home" | "subscriptions" | "library" | "history" | "watch_later";
export type MusicStartPage = "home" | "explore" | "library" | "liked";
export type FormFactor = "default" | "phone" | "tablet" | "automotive";
export type UsernameDisplayMode = "off" | "channel_name" | "name_and_handle" | "handle_and_name";
export type DeArrowThumbMode = "off" | "dearrow" | "video_frame";

export interface TargetStatus {
  key: string;
  package: string;
  enabled: boolean;
  installed: boolean;
  uids: number[];
}

export interface EngineStats {
  requests_total: number;
  requests_mutated: number;
  passthrough_conns: number;
  ads_blocked: number;
  shorts_filtered: number;
  segments_skipped: number;
  time_saved_ms: number;
  ryd_injected: number;
  dearrow_applied: number;
  ai_channels_filtered: number;
  ai_list_entries: number;
  daily_videos_today: number;
  daily_video_limit: number;
  titles_restored: number;
  usernames_resolved: number;
  shorts_rewritten: number;
  sni_parse_misses: number;
  ai_artists_entries: number;
}

export interface SleepTimerStatus {
  active: boolean;
  until_epoch_ms: number;
  remaining_s: number;
}

export interface AbLoopStatus {
  active: boolean;
  mode: LoopMode;
  a_ms: number;
  b_ms: number;
}

export interface StatusResponse {
  version: string;
  running: boolean;
  paused: boolean;
  state: EngineState;
  mode: PresetMode;
  pid: number;
  rss_kb: number;
  uptime_s: number;
  api_level: number;
  ca_mode: "apex_conscrypt" | "missing" | string;
  ca_hash: string;
  ca_mounted: boolean;
  system_clean: boolean;
  net_backend: "ebpf" | "iptables" | "nft" | "none" | string;
  theme_mode: ThemeMode;
  media_engine_running: boolean;
  rules_version: number;
  listen_addr: string;
  targets: TargetStatus[];
  stats: EngineStats;
  sleep_timer: SleepTimerStatus;
  ab_loop: AbLoopStatus;
}

export interface DepurateConfig {
  mode: PresetMode;
  targets: {
    youtube: boolean;
    youtube_music: boolean;
    extra_packages: string[];
  };
  playback: {
    block_ads: boolean;
    background_play: boolean;
    force_original_audio: boolean;
    disable_drc_audio: boolean;
    disable_av1: boolean;
    disable_vp9: boolean;
    disable_hdr: boolean;
    disable_auto_captions: boolean;
    preferred_caption_lang: string;
    secondary_caption_lang: string;
    radio_mode: boolean;
    min_video_height: number;
    max_video_height: number;
    spoof_4k_dimensions: boolean;
    skip_content_warning: boolean;
    disable_continue_watching: boolean;
    disable_popup_panels: boolean;
    disable_autoplay: boolean;
    reverse_playlist: boolean;
    open_shorts_in_player: boolean;
    music_audio_only: boolean;
    music_no_auto_mix: boolean;
    autoplay_mix_limit: number;
    loop_count: number;
    remember_live_position: boolean;
    pause_when_muted: boolean;
    playback_buffer_ms: number;
    disable_fullscreen_gestures: boolean;
    feed_preview_controls: boolean;
    spoof_app_version: string;
  };
  feed: {
    hide_shorts_tab: boolean;
    hide_create_button: boolean;
    hide_subscriptions_tab: boolean;
    hide_you_tab: boolean;
    start_page: StartPage;
    music_start_page: MusicStartPage;
    form_factor: FormFactor;
    hide_shorts_shelves: boolean;
    hide_feed_ads: boolean;
    hide_premium_promos: boolean;
    hide_playables: boolean;
    hide_community_posts: boolean;
    hide_mixes: boolean;
    hide_movies_news: boolean;
    hide_members_only: boolean;
    hide_endscreen_cards: boolean;
    hide_info_cards: boolean;
    hide_related_videos: boolean;
    hide_comments: boolean;
    hide_channel_watermark: boolean;
    hide_merch_shopping: boolean;
    hide_info_panels: boolean;
    hide_filter_bar: boolean;
    hide_horizontal_shelves: boolean;
    hide_live_streams: boolean;
    hide_live_chat: boolean;
    hide_comments_preview: boolean;
    hide_comments_clutter: boolean;
    hide_description_clutter: boolean;
    hide_shorts_clutter: boolean;
    hide_music_shelves: boolean;
    open_live_avatar_channel: boolean;
    hide_action_remix: boolean;
    hide_action_clip: boolean;
    hide_action_thanks: boolean;
    hide_action_download: boolean;
    hide_action_save: boolean;
    hide_action_share: boolean;
    hide_action_ask: boolean;
    hide_action_hype: boolean;
    hide_join_button: boolean;
    daily_video_limit: number;
    hide_watched_threshold: number;
    min_video_duration_min: number;
    max_video_duration_min: number;
    focus_mode: boolean;
    hide_music_samples_tab: boolean;
    hide_music_upgrade_tab: boolean;
    hide_music_explore_tab: boolean;
    hide_autoplay_preview: boolean;
    disable_tv_signin_popup: boolean;
    blocked_keywords: string[];
    custom_filters: string[];
    focus_schedule: string;
  };
  integrations: {
    sponsorblock: boolean;
    sponsorblock_categories: string[];
    sponsorblock_jump_highlight: boolean;
    sponsorblock_min_duration_s: number;
    ryd: boolean;
    dearrow: boolean;
    dearrow_thumbnails: boolean;
    dearrow_thumbnail_mode: DeArrowThumbMode;
    dearrow_timeout_ms: number;
    restore_original_titles: boolean;
    return_youtube_username: UsernameDisplayMode;
    ai_channel_filter: boolean;
    ai_filter_warnlist: boolean;
    aislist_url: string;
    ai_artist_filter: boolean;
    ai_artists_url: string;
    queue_likes_min: number;
    listenbrainz_token: string;
    lastfm_api_key: string;
    lastfm_api_secret: string;
    lastfm_session_key: string;
    rules_auto_update: boolean;
    rules_url: string;
  };
  privacy: {
    ghost_mode: boolean;
    sanitize_share_links: boolean;
    bypass_link_redirects: boolean;
    disable_post_history: boolean;
    bypass_image_region: boolean;
    channel_whitelist: string[];
  };
  theme: {
    mode: ThemeMode;
    custom_bg: string;
    custom_surface: string;
    seekbar_color: string;
    hide_player_button_bg: boolean;
  };
  stealth: {
    dual_stack_ipv6: boolean;
  };
  ui: {
    language: "auto" | LangCode;
  };
}

export interface StealthCheckItem {
  id: string;
  label: string;
  ok: boolean;
  detail: string;
}

export interface StealthVerifyResponse {
  ok: boolean;
  api_level: number;
  checks: StealthCheckItem[];
}

export interface AiSListUpdateResponse {
  ok: boolean;
  entries: number;
}

export interface RulesUpdateResponse {
  ok: boolean;
  version: number;
  ad_markers: number;
}

export interface AiArtistsUpdateResponse {
  ok: boolean;
  entries: number;
}

export interface DnsCheckResponse {
  ok: boolean;
  host: string;
  ips: string[];
  blocked: boolean;
  detail: string;
}

export interface ExecResult {
  errno: number;
  stdout: string;
  stderr: string;
}

export const SPONSORBLOCK_CATEGORIES = [
  "sponsor",
  "selfpromo",
  "interaction",
  "intro",
  "outro",
  "preview",
  "filler",
  "music_offtopic"
] as const;

export const VIDEO_HEIGHT_OPTIONS = [0, 2160, 1440, 1080, 720, 480, 360] as const;

export const SEEKBAR_SWATCHES = [
  { id: "default", hex: "", preview: "#ff0033" },
  { id: "white", hex: "#ffffff", preview: "#ffffff" },
  { id: "teal", hex: "#0f6266", preview: "#0f6266" },
  { id: "amber", hex: "#f59e0b", preview: "#f59e0b" },
  { id: "violet", hex: "#8b5cf6", preview: "#8b5cf6" }
] as const;

/** Written by a test in the core, so both always start from the same settings. */
export const DEFAULT_CONFIG = defaults as DepurateConfig;

export const OFFLINE_STATUS: StatusResponse = {
  version: "0.0.1",
  running: false,
  paused: false,
  state: "offline",
  mode: "normal",
  pid: 0,
  rss_kb: 0,
  uptime_s: 0,
  api_level: 0,
  ca_mode: "missing",
  ca_hash: "",
  ca_mounted: false,
  system_clean: false,
  net_backend: "none",
  theme_mode: "stock",
  media_engine_running: false,
  rules_version: 1,
  listen_addr: "",
  targets: [
    {
      key: "youtube",
      package: "com.google.android.youtube",
      enabled: true,
      installed: false,
      uids: []
    },
    {
      key: "youtube_music",
      package: "com.google.android.apps.youtube.music",
      enabled: true,
      installed: false,
      uids: []
    }
  ],
  stats: {
    requests_total: 0,
    requests_mutated: 0,
    passthrough_conns: 0,
    ads_blocked: 0,
    shorts_filtered: 0,
    segments_skipped: 0,
    time_saved_ms: 0,
    ryd_injected: 0,
    dearrow_applied: 0,
    ai_channels_filtered: 0,
    ai_list_entries: 0,
    daily_videos_today: 0,
    daily_video_limit: 0,
    titles_restored: 0,
    usernames_resolved: 0,
    shorts_rewritten: 0,
    sni_parse_misses: 0,
    ai_artists_entries: 0
  },
  sleep_timer: { active: false, until_epoch_ms: 0, remaining_s: 0 },
  ab_loop: { active: false, mode: "off", a_ms: 0, b_ms: 0 }
};

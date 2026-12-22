import type { DepurateConfig } from "./types";
import type { FeatureSheetId } from "./components/FeaturesTab";

export type SearchNavTarget =
  | { kind: "sheet"; sheet: FeatureSheetId | "language" | "check" | "advanced" | "report" }
  | { kind: "tab"; tab: "appearance" };

export type SearchEntry =
  | {
      id: string;
      kind: "toggle";
      titleKey: string;
      groupKey: string;
      path: string;
      get: (c: DepurateConfig) => boolean;
      keywords: string;
    }
  | {
      id: string;
      kind: "nav";
      titleKey: string;
      groupKey: string;
      target: SearchNavTarget;
      keywords: string;
    };

export function normalizeQuery(raw: string): string {
  return raw
    .toLowerCase()
    .replace(/[\u064B-\u065F\u0670]/g, "")
    .replace(/[أإآ]/g, "ا")
    .replace(/ة/g, "ه")
    .replace(/ى/g, "ي")
    .trim();
}

export const SEARCH_INDEX: SearchEntry[] = [
  {
    id: "block_ads",
    kind: "toggle",
    titleKey: "home.block_ads",
    groupKey: "feat.scope_youtube",
    path: "playback.block_ads",
    get: (c) => c.playback.block_ads,
    keywords: "ads adblock video اعلان اعلانات حجب مانع"
  },
  {
    id: "bg_play",
    kind: "toggle",
    titleKey: "home.background_play",
    groupKey: "feat.scope_youtube",
    path: "playback.background_play",
    get: (c) => c.playback.background_play,
    keywords: "background screen off audio pip خلفية شاشة مغلقة استماع"
  },
  {
    id: "quality_limits",
    kind: "nav",
    titleKey: "feat.quality",
    groupKey: "feat.scope_youtube",
    target: { kind: "sheet", sheet: "quality" },
    keywords: "resolution 1080p 720p 1440p 4k 2160p min max دقة جودة فيديو"
  },
  {
    id: "spoof_4k",
    kind: "toggle",
    titleKey: "quality.spoof_4k",
    groupKey: "feat.quality",
    path: "playback.spoof_4k_dimensions",
    get: (c) => c.playback.spoof_4k_dimensions,
    keywords: "4k 2160p 1440p uhd دقة عالية شاشة"
  },
  {
    id: "avoid_av1",
    kind: "toggle",
    titleKey: "quality.avoid_av1",
    groupKey: "feat.quality",
    path: "playback.disable_av1",
    get: (c) => c.playback.disable_av1,
    keywords: "av1 codec lag stutter تقطع بطء قديم صيغة"
  },
  {
    id: "avoid_vp9",
    kind: "toggle",
    titleKey: "quality.avoid_vp9",
    groupKey: "feat.quality",
    path: "playback.disable_vp9",
    get: (c) => c.playback.disable_vp9,
    keywords: "vp9 h264 avc codec صيغة اخف"
  },
  {
    id: "no_hdr",
    kind: "toggle",
    titleKey: "quality.no_hdr",
    groupKey: "feat.quality",
    path: "playback.disable_hdr",
    get: (c) => c.playback.disable_hdr,
    keywords: "hdr brightness colors سطوع الوان"
  },
  {
    id: "orig_audio",
    kind: "toggle",
    titleKey: "sound.original_voice",
    groupKey: "feat.sound",
    path: "playback.force_original_audio",
    get: (c) => c.playback.force_original_audio,
    keywords: "dubbing auto dub voice language دبلجة صوت اصلي مترجم"
  },
  {
    id: "drc",
    kind: "toggle",
    titleKey: "sound.natural_levels",
    groupKey: "feat.sound",
    path: "playback.disable_drc_audio",
    get: (c) => c.playback.disable_drc_audio,
    keywords: "drc volume loudness stable audio مستوى صوت توازن طبيعي"
  },
  {
    id: "no_auto_subs",
    kind: "toggle",
    titleKey: "sound.no_auto_subs",
    groupKey: "feat.sound",
    path: "playback.disable_auto_captions",
    get: (c) => c.playback.disable_auto_captions,
    keywords: "captions subtitles cc ترجمة تلقائية"
  },
  {
    id: "caption_lang",
    kind: "nav",
    titleKey: "sound.pref_lang",
    groupKey: "feat.sound",
    target: { kind: "sheet", sheet: "sound" },
    keywords: "subtitle language cc arabic english ترجمة لغة"
  },
  {
    id: "autoplay",
    kind: "toggle",
    titleKey: "playback.no_autoplay",
    groupKey: "feat.playback",
    path: "playback.disable_autoplay",
    get: (c) => c.playback.disable_autoplay,
    keywords: "autoplay next video playlist تشغيل تلقائي"
  },
  {
    id: "sleep_timer",
    kind: "nav",
    titleKey: "playback.sleep_title",
    groupKey: "feat.playback",
    target: { kind: "sheet", sheet: "playback" },
    keywords: "sleep timer minutes stop مؤقت نوم دقائق ايقاف"
  },
  {
    id: "loop",
    kind: "nav",
    titleKey: "playback.loop_title",
    groupKey: "feat.playback",
    target: { kind: "sheet", sheet: "playback" },
    keywords: "repeat loop ab segment تكرار اعادة مقطع"
  },
  {
    id: "skip_warnings",
    kind: "toggle",
    titleKey: "playback.skip_warnings",
    groupKey: "feat.playback",
    path: "playback.skip_content_warning",
    get: (c) => c.playback.skip_content_warning,
    keywords: "warning confirm age تحذير محتوى تجاوز"
  },
  {
    id: "still_watching",
    kind: "toggle",
    titleKey: "playback.stop_still_watching",
    groupKey: "feat.playback",
    path: "playback.disable_continue_watching",
    get: (c) => c.playback.disable_continue_watching,
    keywords: "still watching pause prompt هل ما زلت تشاهد توقف"
  },
  {
    id: "reverse_playlist",
    kind: "toggle",
    titleKey: "playback.reverse_playlist",
    groupKey: "feat.playback",
    path: "playback.reverse_playlist",
    get: (c) => c.playback.reverse_playlist,
    keywords: "reverse playlist order عكس قائمة تشغيل"
  },
  {
    id: "pause_muted",
    kind: "toggle",
    titleKey: "playback.pause_muted",
    groupKey: "feat.playback",
    path: "playback.pause_when_muted",
    get: (c) => c.playback.pause_when_muted,
    keywords: "mute volume zero pause كتم صوت ايقاف"
  },
  {
    id: "no_fs_gestures",
    kind: "toggle",
    titleKey: "playback.no_fs_gestures",
    groupKey: "feat.playback",
    path: "playback.disable_fullscreen_gestures",
    get: (c) => c.playback.disable_fullscreen_gestures,
    keywords: "fullscreen swipe gesture سحب ملء الشاشة"
  },
  {
    id: "buffer_spoof",
    kind: "nav",
    titleKey: "playback.buffer",
    groupKey: "feat.playback",
    target: { kind: "sheet", sheet: "playback" },
    keywords: "buffer preload spoof version classic تحميل مسبق اصدار قديم"
  },
  {
    id: "shorts_tab",
    kind: "toggle",
    titleKey: "shorts.hide_tab",
    groupKey: "feat.shorts",
    path: "feed.hide_shorts_tab",
    get: (c) => c.feed.hide_shorts_tab,
    keywords: "shorts tab bottom bar شورتس مقاطع قصيرة تبويب"
  },
  {
    id: "shorts_feeds",
    kind: "toggle",
    titleKey: "shorts.hide_feeds",
    groupKey: "feat.shorts",
    path: "feed.hide_shorts_shelves",
    get: (c) => c.feed.hide_shorts_shelves,
    keywords: "shorts shelves feed search شورتس مقاطع قصيرة ارفف"
  },
  {
    id: "shorts_normal",
    kind: "toggle",
    titleKey: "shorts.open_normal",
    groupKey: "feat.shorts",
    path: "playback.open_shorts_in_player",
    get: (c) => c.playback.open_shorts_in_player,
    keywords: "shorts player seekbar normal شورتس مشغل عادي"
  },
  {
    id: "shorts_clutter",
    kind: "toggle",
    titleKey: "shorts.hide_clutter",
    groupKey: "feat.shorts",
    path: "feed.hide_shorts_clutter",
    get: (c) => c.feed.hide_shorts_clutter,
    keywords: "shorts clean remix overlay شورتس تنظيف"
  },
  {
    id: "start_page",
    kind: "nav",
    titleKey: "hometabs.start_page",
    groupKey: "feat.home_tabs",
    target: { kind: "sheet", sheet: "homeTabs" },
    keywords: "start page subscriptions library tablet layout صفحة بداية اشتراكات تابلت"
  },
  {
    id: "music_start_page",
    kind: "nav",
    titleKey: "hometabs.start_page",
    groupKey: "feat.scope_music",
    target: { kind: "sheet", sheet: "musicFilter" },
    keywords: "start page music explore library liked صفحة بداية موسيقى استكشاف مكتبة"
  },
  {
    id: "hide_create",
    kind: "toggle",
    titleKey: "hometabs.hide_create",
    groupKey: "feat.home_tabs",
    path: "feed.hide_create_button",
    get: (c) => c.feed.hide_create_button,
    keywords: "create upload plus button زر الانشاء رفع +"
  },
  {
    id: "hide_subs",
    kind: "toggle",
    titleKey: "hometabs.hide_subs",
    groupKey: "feat.home_tabs",
    path: "feed.hide_subscriptions_tab",
    get: (c) => c.feed.hide_subscriptions_tab,
    keywords: "subscriptions tab bottom اشتراكات تبويب"
  },
  {
    id: "hide_you",
    kind: "toggle",
    titleKey: "hometabs.hide_you",
    groupKey: "feat.home_tabs",
    path: "feed.hide_you_tab",
    get: (c) => c.feed.hide_you_tab,
    keywords: "you library tab انت مكتبة تبويب"
  },
  {
    id: "feed_ads",
    kind: "toggle",
    titleKey: "clutter.feed_ads",
    groupKey: "feat.clutter",
    path: "feed.hide_feed_ads",
    get: (c) => c.feed.hide_feed_ads,
    keywords: "feed ads sponsored اعلانات قوائم"
  },
  {
    id: "premium_promos",
    kind: "toggle",
    titleKey: "clutter.premium",
    groupKey: "feat.clutter",
    path: "feed.hide_premium_promos",
    get: (c) => c.feed.hide_premium_promos,
    keywords: "premium banner promo بريميوم اشتراك لافتات"
  },
  {
    id: "comments",
    kind: "toggle",
    titleKey: "clutter.comments",
    groupKey: "feat.clutter",
    path: "feed.hide_comments",
    get: (c) => c.feed.hide_comments,
    keywords: "comments hide تعليقات اخفاء"
  },
  {
    id: "endscreen",
    kind: "toggle",
    titleKey: "clutter.endscreen",
    groupKey: "feat.clutter",
    path: "feed.hide_endscreen_cards",
    get: (c) => c.feed.hide_endscreen_cards,
    keywords: "endscreen end cards بطاقات نهاية الفيديو"
  },
  {
    id: "posts",
    kind: "toggle",
    titleKey: "clutter.posts",
    groupKey: "feat.clutter",
    path: "feed.hide_community_posts",
    get: (c) => c.feed.hide_community_posts,
    keywords: "community posts polls منشورات منتدى"
  },
  {
    id: "mixes",
    kind: "toggle",
    titleKey: "clutter.mixes",
    groupKey: "feat.clutter",
    path: "feed.hide_mixes",
    get: (c) => c.feed.hide_mixes,
    keywords: "mixes playlists مزيج قوائم"
  },
  {
    id: "watermark",
    kind: "toggle",
    titleKey: "clutter.watermark",
    groupKey: "feat.clutter",
    path: "feed.hide_channel_watermark",
    get: (c) => c.feed.hide_channel_watermark,
    keywords: "watermark logo player علامة مائية شعار القناة"
  },
  {
    id: "live_chat",
    kind: "toggle",
    titleKey: "clutter.live_chat",
    groupKey: "feat.clutter",
    path: "feed.hide_live_chat",
    get: (c) => c.feed.hide_live_chat,
    keywords: "live chat reactions دردشة بث مباشر"
  },
  {
    id: "clutter_all",
    kind: "nav",
    titleKey: "clutter.sec_keywords",
    groupKey: "feat.clutter",
    target: { kind: "sheet", sheet: "clutter" },
    keywords: "keywords blocked watched duration buttons schedule كلمات محجوبة مدة ازرار جدول تركيز"
  },
  {
    id: "sponsorblock",
    kind: "toggle",
    titleKey: "smart.sb_enable",
    groupKey: "feat.sponsors_titles",
    path: "integrations.sponsorblock",
    get: (c) => c.integrations.sponsorblock,
    keywords: "sponsorblock sponsor intro outro skip رعاية سبونسر تخطي"
  },
  {
    id: "ryd",
    kind: "toggle",
    titleKey: "smart.ryd",
    groupKey: "feat.sponsors_titles",
    path: "integrations.ryd",
    get: (c) => c.integrations.ryd,
    keywords: "dislike ryd return youtube dislikes ديسلايك عدم الاعجاب"
  },
  {
    id: "dearrow",
    kind: "toggle",
    titleKey: "smart.dearrow",
    groupKey: "feat.sponsors_titles",
    path: "integrations.dearrow",
    get: (c) => c.integrations.dearrow,
    keywords: "dearrow clickbait titles thumbnails عناوين صور مصغرة"
  },
  {
    id: "orig_titles",
    kind: "toggle",
    titleKey: "smart.original_titles",
    groupKey: "feat.sponsors_titles",
    path: "integrations.restore_original_titles",
    get: (c) => c.integrations.restore_original_titles,
    keywords: "translate title original عنوان اصلي ترجمة"
  },
  {
    id: "ai_channels",
    kind: "toggle",
    titleKey: "smart.ai_enable",
    groupKey: "feat.sponsors_titles",
    path: "integrations.ai_channel_filter",
    get: (c) => c.integrations.ai_channel_filter,
    keywords: "ai slop channels aislist ذكاء اصطناعي قنوات"
  },
  {
    id: "sb_categories",
    kind: "nav",
    titleKey: "smart.sec_sponsors",
    groupKey: "feat.sponsors_titles",
    target: { kind: "sheet", sheet: "sponsorsTitles" },
    keywords: "sponsorblock categories highlight username handle فئات تخطي اسم القناة"
  },
  {
    id: "daily_limit",
    kind: "nav",
    titleKey: "privacy.sec_daily",
    groupKey: "feat.daily_privacy",
    target: { kind: "sheet", sheet: "dailyPrivacy" },
    keywords: "daily limit cap videos whitelist حد يومي مشاهدة قنوات مستثناة"
  },
  {
    id: "ghost_mode",
    kind: "toggle",
    titleKey: "privacy.private_view",
    groupKey: "feat.daily_privacy",
    path: "privacy.ghost_mode",
    get: (c) => c.privacy.ghost_mode,
    keywords: "ghost private incognito history مشاهدة خاصة سجل خصوصية"
  },
  {
    id: "clean_links",
    kind: "toggle",
    titleKey: "privacy.clean_links",
    groupKey: "feat.daily_privacy",
    path: "privacy.sanitize_share_links",
    get: (c) => c.privacy.sanitize_share_links,
    keywords: "share link tracking si تنظيف روابط مشاركة تتبع"
  },
  {
    id: "direct_links",
    kind: "toggle",
    titleKey: "privacy.direct_links",
    groupKey: "feat.daily_privacy",
    path: "privacy.bypass_link_redirects",
    get: (c) => c.privacy.bypass_link_redirects,
    keywords: "redirect direct links روابط مباشرة تحويل"
  },
  {
    id: "ytm_audio_only",
    kind: "toggle",
    titleKey: "music.audio_only",
    groupKey: "feat.scope_music",
    path: "playback.music_audio_only",
    get: (c) => c.playback.music_audio_only,
    keywords: "music audio only data يوتيوب ميوزيك موسيقى صوت فقط بيانات"
  },
  {
    id: "ytm_no_mix",
    kind: "toggle",
    titleKey: "music.no_mix",
    groupKey: "feat.scope_music",
    path: "playback.music_no_auto_mix",
    get: (c) => c.playback.music_no_auto_mix,
    keywords: "music mix radio queue موسيقى مزيج تلقائي"
  },
  {
    id: "ytm_upgrade",
    kind: "toggle",
    titleKey: "music.hide_upgrade",
    groupKey: "feat.scope_music",
    path: "feed.hide_music_upgrade_tab",
    get: (c) => c.feed.hide_music_upgrade_tab,
    keywords: "music upgrade tab premium ترقية موسيقى"
  },
  {
    id: "ytm_samples",
    kind: "toggle",
    titleKey: "music.hide_samples",
    groupKey: "feat.scope_music",
    path: "feed.hide_music_samples_tab",
    get: (c) => c.feed.hide_music_samples_tab,
    keywords: "music samples tab عينات موسيقى"
  },
  {
    id: "ytm_explore",
    kind: "toggle",
    titleKey: "music.hide_explore",
    groupKey: "feat.scope_music",
    path: "feed.hide_music_explore_tab",
    get: (c) => c.feed.hide_music_explore_tab,
    keywords: "music explore tab استكشاف موسيقى"
  },
  {
    id: "ytm_shelves",
    kind: "toggle",
    titleKey: "music.hide_shelves",
    groupKey: "feat.scope_music",
    path: "feed.hide_music_shelves",
    get: (c) => c.feed.hide_music_shelves,
    keywords: "music shelves speed dial ask رفوف موسيقى"
  },
  {
    id: "ytm_ai_artists",
    kind: "toggle",
    titleKey: "music.ai_artists",
    groupKey: "feat.scope_music",
    path: "integrations.ai_artist_filter",
    get: (c) => c.integrations.ai_artist_filter,
    keywords: "ai music artists ذكاء اصطناعي موسيقى"
  },
  {
    id: "ytm_scrobble",
    kind: "nav",
    titleKey: "music.scrobbling",
    groupKey: "feat.scope_music",
    target: { kind: "sheet", sheet: "scrobble" },
    keywords: "lastfm last.fm listenbrainz scrobble history سجل استماع موسيقى"
  },
  {
    id: "theme_amoled",
    kind: "nav",
    titleKey: "nav.appearance",
    groupKey: "theme.sec_presets",
    target: { kind: "tab", tab: "appearance" },
    keywords: "theme amoled black material you seekbar color dimness مظهر الوان اسود نقي شريط التقدم تعتيم"
  },
  {
    id: "protection_check",
    kind: "nav",
    titleKey: "settings.check_protection",
    groupKey: "nav.settings",
    target: { kind: "sheet", sheet: "check" },
    keywords: "stealth ebpf dns check protection فحص حماية عزل توجيه"
  },
  {
    id: "backup_reset",
    kind: "nav",
    titleKey: "settings.backup_adv",
    groupKey: "nav.settings",
    target: { kind: "sheet", sheet: "advanced" },
    keywords: "backup export import reset ipv6 نسخ احتياطي تصدير استيراد اعادة ضبط"
  },
  {
    id: "report",
    kind: "nav",
    titleKey: "settings.report",
    groupKey: "nav.settings",
    target: { kind: "sheet", sheet: "report" },
    keywords: "report problem bug issue github log help crash بلاغ ابلاغ مشكلة خطا سجل تقرير مساعدة"
  },
  {
    id: "language",
    kind: "nav",
    titleKey: "settings.language",
    groupKey: "nav.settings",
    target: { kind: "sheet", sheet: "language" },
    keywords: "language arabic english لغة عربي انجليزي"
  }
];

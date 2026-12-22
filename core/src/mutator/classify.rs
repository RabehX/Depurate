//! Decides which feed items to hide. Every option is one row in `CHECKS`.

use crate::config::Config;
use crate::mutator::feed::FeedCtx;
use crate::mutator::ids::*;
use crate::mutator::search::{Groups, Searcher, SearcherBuilder};
use crate::mutator::{badges, shopping};
use crate::proto::{bytes_tag, contains_bytes, fields, has_any, has_any_field_id, has_extension};
use crate::rules::FeedRules;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DropReason {
    Ad,
    Short,
    AiChannel,
    Clutter,
}

// Items and pages that some checks must leave alone.
pub(super) const COMMENTS: u8 = 1;
pub(super) const COMMUNITY_PAGE: u8 = 2;
pub(super) const LIBRARY_PAGE: u8 = 4;

type AnyOf = &'static [&'static [u8]];

/// Matches an item with a marker from every group in `all` and none from `unless`.
/// The rarest group goes last: it alone makes an item worth a closer look.
struct Combo {
    all: &'static [AnyOf],
    unless: AnyOf,
}

const fn all(all: &'static [AnyOf]) -> Combo {
    Combo { all, unless: &[] }
}

type ItemTest = fn(&[u8]) -> bool;

struct Check {
    enabled: fn(&Config) -> bool,
    reason: DropReason,
    /// Markers from the rules file; any one is enough.
    markers: Option<fn(&FeedRules) -> &[String]>,
    combos: &'static [Combo],
    /// An extension that also counts as a match, when the test on the item agrees.
    extension: Option<(u32, ItemTest)>,
    spares: u8,
}

const CLUTTER: Check =
    Check { enabled: |_| false, reason: DropReason::Clutter, markers: None, combos: &[], extension: None, spares: 0 };

const LOCKUPS: AnyOf = &[b"lockup.e", b"video_lockup_with_attachment.e"];
const SHELF: AnyOf = &[b"horizontal_shelf.e"];
const SHELVES: AnyOf = &[b"horizontal_shelf.e", b"horizontal_shelf_slots.e"];
const LIBRARY_SHELVES: AnyOf = &[b"FEhistory", b"FEplaylist_aggregation"];

/// In order: the first match decides what an item is counted as.
static CHECKS: &[Check] = &[
    Check {
        enabled: |c| c.feed.hide_feed_ads,
        reason: DropReason::Ad,
        markers: Some(|r| &r.ad_markers),
        combos: &[
            all(&[&[AD_SLOT_TAG, AD_SLOT_848_TAG]]),
            all(&[&[b"expandable_metadata.e", b"inline_expander"], &[b"gstatic.com/shopping"]]),
            all(&[&[b"music_circle_icon_button.e"], &[b"music_compact_banner.e"]]),
            all(&[&[b"reel_carousel.e"], &[b"/youtube?p=ppp"]]),
        ],
        spares: COMMENTS,
        ..CLUTTER
    },
    Check {
        enabled: |c| c.feed.hide_premium_promos,
        reason: DropReason::Ad,
        markers: Some(|r| &r.premium_promo_markers),
        combos: &[
            Combo { all: &[&[b"statement_banner"]], unless: &[b"EgliaWd5b29kbGU"] },
            all(&[LOCKUPS, &[b"gstatic.com/youtube/img/promos/"]]),
            Combo { all: &[SHELVES, &[b"SPunlimited"]], unless: LIBRARY_SHELVES },
            all(&[&[b"music_recap_banner.e"], &[b"SPunlimited"]]),
        ],
        extension: Some((BADGE, |item| has_any(item, LOCKUPS) && has_premium_badge(item, 16))),
        spares: COMMENTS,
    },
    Check {
        enabled: Config::hides_shorts_shelves,
        reason: DropReason::Short,
        markers: Some(|r| &r.shorts_markers),
        combos: &[Combo {
            all: &[
                &[
                    b"compact_video.e",
                    b"video_lockup_with_attachment.e",
                    b"video_card.e",
                    b"lockup.e",
                    b"horizontal_shelf.e",
                ],
                &[b"/frame0.jpg", b"/oardefault.jpg", b"/oar1.jpg", b"/oar2.jpg", b"/oar3.jpg"],
            ],
            unless: &[b"/mqdefault.jpg"],
        }],
        ..CLUTTER
    },
    Check {
        enabled: |c| c.feed.hide_playables,
        markers: Some(|r| &r.playables_markers),
        combos: &[all(&[SHELF, &[b"FEmini_app_destination"]])],
        ..CLUTTER
    },
    Check {
        enabled: |c| c.feed.hide_community_posts,
        markers: Some(|r| &r.community_post_markers),
        combos: &[all(&[&[b"lockup.e"], &[b"FEpost_home"]]), all(&[SHELF, &[b"post_base_wrapper_slim.e"]])],
        spares: COMMUNITY_PAGE,
        ..CLUTTER
    },
    Check {
        enabled: |c| c.feed.hide_mixes,
        combos: &[Combo {
            all: &[&[b"lockup.e", b"video_lockup_with_attachment.e", b"compact_video.e"], &[b"list=RD", b"_mix_"]],
            unless: &[b"cell_description_body", b"channel_profile"],
        }],
        ..CLUTTER
    },
    Check {
        enabled: |c| c.feed.hide_movies_news,
        markers: Some(|r| &r.movies_news_markers),
        combos: &[
            all(&[&[b"video_lockup_with_attachment.e", b"horizontal_shelf.e"], &[b"FEstorefront"]]),
            all(&[SHELF, &[b"movie_card.e"]]),
        ],
        spares: LIBRARY_PAGE,
        ..CLUTTER
    },
    Check {
        enabled: |c| c.feed.hide_members_only,
        markers: Some(|r| &r.members_only_markers),
        combos: &[
            all(&[&[b"shelf_header.e"], &[b"VLUUMO"]]),
            all(&[
                &[b"compact_video.e", b"grid_video_wrapper.e", b"lockup.e", b"video_lockup_with_attachment.e"],
                &[b"yt_fill_experimental_star_circle", b"yt_fill_memberships_black"],
            ]),
        ],
        ..CLUTTER
    },
    Check {
        enabled: |c| c.feed.hide_action_ask,
        combos: &[
            all(&[&[b"cell_expandable_metadata.e"]]),
            all(&[&[b"expandable_metadata", b"inline_expander"], &[b"PAfeedback_genai"]]),
        ],
        ..CLUTTER
    },
    Check { enabled: |c| c.feed.hide_info_cards, markers: Some(|r| &r.infocard_litho_markers), ..CLUTTER },
    Check {
        enabled: |c| c.feed.hide_channel_watermark,
        combos: &[all(&[&[b"featured_channel_watermark_overlay"]])],
        ..CLUTTER
    },
    Check {
        enabled: |c| c.feed.hide_merch_shopping,
        markers: Some(|r| &r.merch_shopping_markers),
        spares: COMMENTS,
        ..CLUTTER
    },
    Check {
        enabled: |c| c.feed.hide_info_panels,
        markers: Some(|r| &r.info_panel_markers),
        spares: COMMENTS,
        ..CLUTTER
    },
    Check {
        enabled: |c| c.feed.hide_filter_bar,
        combos: &[all(&[&[b"chip_bar", b"chips_shelf"]])],
        extension: Some((FILTER_CHIPS, |item| has_extension(item, FILTER_CHIPS))),
        ..CLUTTER
    },
    Check {
        enabled: |c| c.feed.hide_horizontal_shelves,
        combos: &[Combo {
            all: &[&[b"mixed_content_shelf.e", b"horizontal_shelf.e", b"horizontal_shelf_slots.e"]],
            unless: LIBRARY_SHELVES,
        }],
        spares: COMMENTS | LIBRARY_PAGE,
        ..CLUTTER
    },
    Check {
        enabled: |c| c.feed.hide_live_streams,
        combos: &[all(&[LOCKUPS, &[b"yt_outline_live_black", b"yt_outline_experimental_live_black"]])],
        ..CLUTTER
    },
    Check { enabled: |c| c.feed.hide_live_chat, markers: Some(|r| &r.live_chat_markers), ..CLUTTER },
    Check {
        enabled: |c| c.feed.hide_comments_preview,
        combos: &[all(&[&[
            b"comments_entry_point_teaser.e",
            b"video_metadata_carousel",
            b"teaser_carousel_with_controller",
        ]])],
        ..CLUTTER
    },
    Check { enabled: |c| c.feed.hide_comments_clutter, markers: Some(|r| &r.comments_clutter_markers), ..CLUTTER },
    Check {
        enabled: |c| c.feed.hide_description_clutter,
        markers: Some(|r| &r.description_clutter_markers),
        ..CLUTTER
    },
    Check { enabled: |c| c.feed.hide_shorts_clutter, markers: Some(|r| &r.shorts_clutter_markers), ..CLUTTER },
    Check { enabled: |c| c.feed.hide_music_shelves, markers: Some(|r| &r.music_shelves_markers), ..CLUTTER },
];

/// A check whose markers have become bits.
struct Filter {
    check: &'static Check,
    /// Matches when every `all` bit is there and no `unless` bit is.
    combos: Vec<(Groups, Groups)>,
    extension: Groups,
}

impl Filter {
    fn matches(&self, item: &[u8], found: Groups) -> bool {
        self.combos.iter().any(|&(all, unless)| found & all == all && found & unless == 0)
            || self.check.extension.is_some_and(|(_, test)| found & self.extension != 0 && test(item))
    }
}

/// The enabled checks, compiled into one search.
pub(super) struct Filters {
    pub searcher: Searcher,
    list: Vec<Filter>,
    /// Data without any of these is left alone.
    pub triggers: Groups,
    pub comment_section: Groups,
    pub shopping: Groups,
    comment_item: Groups,
    user_words: Groups,
}

impl Filters {
    pub fn new(cfg: &Config, rules: &FeedRules) -> Self {
        let mut search = SearcherBuilder::default();
        let mut triggers = 0;
        let mut list = Vec::new();
        for check in CHECKS.iter().filter(|check| (check.enabled)(cfg)) {
            let mut combos: Vec<_> = check.markers.iter().map(|markers| (search.group(markers(rules)), 0)).collect();
            triggers |= combos.iter().fold(0, |bits, (all, _)| bits | all);
            for combo in check.combos {
                let groups: Vec<Groups> = combo.all.iter().map(|group| search.group(*group)).collect();
                triggers |= groups.last().unwrap_or(&0);
                combos.push((groups.iter().fold(0, |bits, bit| bits | bit), search.group(combo.unless)));
            }
            let extension = check.extension.map_or(0, |(number, _)| search.group([bytes_tag(number)]));
            triggers |= extension;
            list.push(Filter { check, combos, extension });
        }
        let feed = &cfg.feed;
        let mut group_if = |enabled: bool, search: &mut SearcherBuilder, markers: Vec<Vec<u8>>| {
            let bit = if enabled { search.group(markers) } else { 0 };
            triggers |= bit;
            bit
        };
        let bytes = |words: &[String]| words.iter().map(|w| w.clone().into_bytes()).collect::<Vec<_>>();
        let tags = |extensions: &[u32]| extensions.iter().copied().map(bytes_tag).collect::<Vec<_>>();
        let checks_length = feed.min_video_duration_min > 0 || feed.max_video_duration_min > 0;
        group_if(feed.hide_feed_ads, &mut search, tags(&rules.ad_extensions));
        group_if(feed.hide_watched_threshold > 0 || checks_length, &mut search, tags(&badges::OVERLAY_HOLDERS));
        group_if(cfg.integrations.ai_channel_filter, &mut search, tags(&[BROWSE_ENDPOINT]));
        let comment_section = group_if(feed.hide_comments, &mut search, bytes(&rules.comment_section_markers));
        let shopping = group_if(feed.hide_merch_shopping, &mut search, shopping::markers(rules));
        let user_words =
            search.group_ignoring_case(feed.blocked_keywords.iter().chain(&feed.custom_filters).map(|w| w.trim()));
        Self {
            comment_item: search.group(["comment_thread", "|comment.", "library_recent_shelf"]),
            triggers: triggers | user_words,
            comment_section,
            shopping,
            user_words,
            list,
            searcher: search.build(),
        }
    }
}

/// Why this item should be hidden, if it should.
pub(super) fn classify(item: &[u8], ctx: &FeedCtx) -> Option<DropReason> {
    let (cfg, rules, filters) = (ctx.cfg, &ctx.rules.feed, &ctx.policy.filters);
    if cfg.feed.hide_feed_ads && has_any_field_id(item, &rules.ad_extensions) {
        return Some(DropReason::Ad);
    }
    let found = ctx.groups_in(item);
    if item.len() >= rules.max_item_bytes || !ctx.is_worth_a_look(found) {
        return None;
    }
    let is_comment = found & filters.comment_item != 0;
    let spared = ctx.spares | if is_comment { COMMENTS } else { 0 };
    let is_hit = |filter: &&Filter| filter.check.spares & spared == 0 && filter.matches(item, found);
    if let Some(filter) = filters.list.iter().find(is_hit) {
        return Some(filter.check.reason);
    }
    if spared & (COMMENTS | LIBRARY_PAGE) == 0 && (is_watched(item, cfg) || has_unwanted_length(item, cfg)) {
        return Some(DropReason::Clutter);
    }
    if ctx.ai_channels().is_some_and(|list| list.matches_item(item))
        || ctx.ai_artists().is_some_and(|list| list.matches_item(item))
    {
        return Some(DropReason::AiChannel);
    }
    (!is_comment && found & filters.user_words != 0).then_some(DropReason::Clutter)
}

fn is_watched(item: &[u8], cfg: &Config) -> bool {
    let limit = cfg.feed.hide_watched_threshold;
    limit > 0 && badges::watch_progress_pct(item).is_some_and(|pct| pct >= limit as f32)
}

fn has_unwanted_length(item: &[u8], cfg: &Config) -> bool {
    let min = u64::from(cfg.feed.min_video_duration_min) * 60;
    let max = u64::from(cfg.feed.max_video_duration_min) * 60;
    (min > 0 || max > 0) && badges::video_duration_secs(item).is_some_and(|secs| secs < min || (max > 0 && secs > max))
}

/// Looks for badge type 11, "Premium", anywhere in the item.
fn has_premium_badge(buf: &[u8], depth_left: u8) -> bool {
    contains_bytes(buf, BADGE_VM_TAG)
        && fields(buf).any(|f| match f.as_borrowed_bytes() {
            Some(badge) if f.number == BADGE => fields(badge).any(|b| b.number == 3 && b.as_varint() == Some(11)),
            Some(val) => depth_left > 0 && has_premium_badge(val, depth_left - 1),
            None => false,
        })
}

//! Field and extension numbers seen in InnerTube messages.

pub const WATCH_ENDPOINT: u32 = 48687757;
pub const BROWSE_ENDPOINT: u32 = 48687626;
pub const REEL_WATCH_ENDPOINT: u32 = 139608561;
pub const COMMAND: u32 = 169495254;
pub const REEL_PROMO_COMMAND: u32 = 204158123;
pub const ONESIE: u32 = 79857908;
pub const YOU_THERE: u32 = 126827209;

pub const ITEM_SECTION: u32 = 50195462;
pub const SHELF_GRID: u32 = 51431404;
pub const WATCH_COLUMN: u32 = 51779735;
pub const PLAYLIST_PANEL: u32 = 50631000;
/// Where YouTube Music keeps the songs that come next, inside the main column.
pub const MUSIC_QUEUE: [u32; 9] = [125354411, 7, 91700600, 1, TAB, 4, 278751218, 1, PLAYLIST_PANEL];
/// Where the page of a video shows the title.
pub const HEADLINE: [u32; 17] =
    [7, WATCH_COLUMN, 1, 49399797, 1, 216561405, 1, ELEMENT, 172660663, 1, 168777401, 5, 377581260, 6, 1019, 1, 1];
pub const AUTOPLAY: u32 = 46659098;
/// What lies over the video itself, such as the channel's watermark.
pub const PLAYER_OVERLAY_LIST: u32 = 401855120;
pub const PLAYER_OVERLAYS: u32 = 78882851;
pub const AUTOPLAY_OVERLAY: u32 = 92155347;
pub const FULLSCREEN_BAR: u32 = 386137609;
/// The button with three dots: its icon (1), its menu (2), and the buttons that did not fit (3).
pub const MENU_BUTTON: u32 = 37098;
pub const ENDSCREEN_OVERLAY: u32 = 29209665;
pub const AD_SLOT: u32 = 424701016;
pub const AD_SLOT_848: u32 = 84813246;
pub const AD_OVERLAY: u32 = 62960614;
pub const ENGAGEMENT_PANEL: u32 = 138681066;
pub const POPUP_ACTIONS: [u32; 2] = [138681778, 195556862];

pub const ELEMENT: u32 = 153515154;
pub const VIDEO: u32 = 232954548;
pub const VIDEO_IN_CONTEXT: u32 = 232971250;
pub const VIDEO_THUMBNAIL: u32 = 234662488;
pub const LOCKUP: u32 = 413471385;
pub const METADATA_ROWS: u32 = 514549827;
pub const FILTER_CHIPS: u32 = 213380311;
pub const TABBED_PAGE: u32 = 58173949;
pub const TAB: u32 = 58174010;
pub const MUSIC_ROW: u32 = 410090561;
pub const MENU_HEADER: u32 = 1051;
pub const DECORATED_AVATAR: u32 = 1105;
pub const BADGE: u32 = 1147;
/// Holds the `.eml` templates every other field refers to.
pub const FRAMEWORK_UPDATES: u32 = 777;

/// Messages that only wrap other elements.
pub const ELEMENT_WRAPPERS: [u32; 3] = [ELEMENT, 172660663, 168777401];

// The same numbers as they appear on the wire, for finding them anywhere in raw bytes.
macro_rules! tags {
    ($($name:ident = $number:ident;)*) => {
        $(pub const $name: &[u8] = &tag::<{ tag_len($number) }>($number);)*
    };
}

tags! {
    ONESIE_EXT_TAG = ONESIE;
    AD_SLOT_TAG = AD_SLOT;
    AD_SLOT_848_TAG = AD_SLOT_848;
    REEL_WATCH_EP_TAG = REEL_WATCH_ENDPOINT;
    DECORATED_AVATAR_TAG = DECORATED_AVATAR;
    YOU_THERE_TAG = YOU_THERE;
    BADGE_VM_TAG = BADGE;
    BROWSE_EP_TAG = BROWSE_ENDPOINT;
    WATCH_EP_TAG = WATCH_ENDPOINT;
    METADATA_ROWS_TAG = METADATA_ROWS;
    MUSIC_ROW_TAG = MUSIC_ROW;
    MENU_HEADER_TAG = MENU_HEADER;
}

/// The value a length-delimited field with this number starts with, before it is written as a varint.
const fn tag_value(number: u32) -> u64 {
    (number as u64) << 3 | 2
}

const fn tag_len(number: u32) -> usize {
    (u64::BITS - tag_value(number).leading_zeros()).div_ceil(7) as usize
}

/// `proto::bytes_tag`, worked out while compiling.
const fn tag<const LEN: usize>(number: u32) -> [u8; LEN] {
    let mut bytes = [0; LEN];
    let mut at = 0;
    while at < LEN {
        let more = if at + 1 < LEN { 0x80 } else { 0 };
        bytes[at] = (tag_value(number) >> (7 * at)) as u8 & 0x7f | more;
        at += 1;
    }
    bytes
}

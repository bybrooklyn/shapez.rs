//! The in-game HUD: the buildings toolbar, the vignette, the keybinding
//! overlay, the pinned shapes (the current goal first), the game menu, the
//! upgrades shop, the level-complete screen and the notifications.
//!
//! Upstream builds these from HTML and CSS; here every box is computed from
//! the same CSS values in `rem` (see [`rem_for`]) and drawn on the canvas.
//! The same layout functions serve drawing and hit testing, so what you see
//! is what you click.

use shapez_render::canvas::Canvas;
use shapez_render::draw::{Rect, Rgba, Space};
use shapez_render::format::{format_big_number, js_to_fixed};
use shapez_render::strings;
use shapez_render::text::Align;
use shapez_sim::building::{MetaBuilding, Variant};
use shapez_sim::levels::{REGULAR_MODE_LEVELS, Reward, UpgradeId, upgrades};
use shapez_sim::save::SaveExtras;
use shapez_sim::shape::Shape;
use shapez_sim::{GameMode, Layer, World};

use crate::audio::{self, Sound};
use crate::building_info;
use crate::input::{Key, bindings};
use crate::shape_viewer::ShapeViewer;

pub(crate) const S: Space = Space::Screen;

/// What `font-weight: bold` does in upstream's HTML HUD: nothing. Its one
/// font face is regular and `html, body` set `font-synthesis: none`, so
/// bold DOM text renders at regular weight. So does bold text on the game
/// canvas, which is in the page ([`shapez_render::canvas::GAME_CANVAS_BOLD`]);
/// offscreen canvases do embolden.
pub(crate) const DOM_BOLD: bool = false;

/// The `uiScale` setting's factor, as `f32` bits (1.0 by default).
static UI_SCALE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3f80_0000);

/// Sets the `uiScale` setting's factor (`getInterfaceScaleValue()`).
pub fn set_ui_scale(scale: f32) {
    UI_SCALE.store(scale.to_bits(), std::sync::atomic::Ordering::Relaxed);
}

fn ui_scale() -> f32 {
    f32::from_bits(UI_SCALE.load(std::sync::atomic::Ordering::Relaxed))
}

/// `getEffectiveUiScale()`: the platform scale times the `uiScale`
/// setting (the root font size is ten times it, rounded).
pub fn effective_ui_scale(viewport: [f32; 2]) -> f32 {
    (viewport[0].min(viewport[1]) / 1000.0 * 1.9).clamp(0.1, 10.0) * ui_scale()
}

/// The CSS root font size for a window of `viewport` CSS pixels
/// (`Application.checkResize`): the platform scale `min(w, h) / 1000 * 1.9`,
/// clamped to 0.1..10, times the `uiScale` setting, times 10, rounded to two
/// decimals.
pub fn rem_for(viewport: [f32; 2]) -> f32 {
    let base = (viewport[0].min(viewport[1]) / 1000.0 * 1.9).clamp(0.1, 10.0);
    (base * ui_scale() * 10.0 * 100.0).round() / 100.0
}

/// `getBlueprintShapeKey()` in the regular game mode.
pub const BLUEPRINT_SHAPE: &str = "CbCbCbRb:CwCwCwCw";

/// How long a notification stays (`notificationDuration`).
const NOTIFICATION_SECONDS: f64 = 3.0;
/// The unlock screen's button stays locked this long (`buttonShowTimeout`).
const UNLOCK_BUTTON_DELAY: f64 = 1.5;

// ---- colors (variables.scss and the part's own CSS) ----------------------

pub(crate) const BODY_TEXT: Rgba = Rgba::hex(0x555555);
pub(crate) const GREEN: Rgba = Rgba::hex(0x66bb6a);
const BLUE: Rgba = Rgba::from_rgba(74, 151, 223, 1.0);
/// `rgba(lighten($colorBlueBright, 9%), 0.4)` (lightness in HSL).
const SELECTED_BG: Rgba = Rgba::from_rgba(113, 173, 230, 0.4);
const HOVER_BG: Rgba = Rgba::from_rgba(30, 40, 90, 0.1);
/// `rgba($ingameHudBg, 0.07)`: Sass replaces the alpha.
const TOOLBAR_BG: Rgba = Rgba::from_rgba(0x33, 0x34, 0x3b, 0.07);
/// The frosted glass the settings float on over the game (and the main
/// menu's boxes): what's behind is blurred this much (rem)...
pub(crate) const FROST_BLUR_REM: f32 = 1.2;
/// ...then tinted with the page color at this opacity,
pub(crate) const FROST_PAGE_ALPHA: f32 = 0.38;
/// panels (the white container) at this one,
pub(crate) const FROST_PANEL_ALPHA: f32 = 0.5;
/// and the cards and buttons on them at this one.
pub(crate) const FROST_CARD_ALPHA: f32 = 0.6;
/// The softer drop shadow under frosted boxes (upstream uses 0.2).
pub(crate) const FROST_SHADOW: f32 = 0.1;
pub(crate) const MODAL_BG: Rgba = Rgba::from_rgba(160, 165, 180, 0.8);
/// `.ingameDialog` in the dark theme: lightness($darkModeGameBackground,
/// -5%) at 0.9.
pub(crate) const DARK_MODAL_BG: Rgba = Rgba::from_rgba(72, 76, 88, 0.9);
/// `.dialogInner` in the dark theme: lightness($darkModeControlsBackground,
/// -5%).
pub(crate) const DARK_DIALOG_BG: Rgba = Rgba::from_rgba(61, 64, 74, 1.0);
/// `$darkModeControlsBackground`: lightness($darkModeGameBackground, -5%).
pub(crate) const DARK_CONTROLS_BG: Rgba = Rgba::from_rgba(72, 76, 88, 1.0);
const PINNED_TEXT: Rgba = Rgba::hex(0x333438);
const TIER_COLORS: [Rgba; 7] = [
    Rgba::from_rgba(73, 186, 190, 1.0),
    Rgba::from_rgba(88, 110, 207, 1.0),
    Rgba::from_rgba(189, 100, 192, 1.0),
    Rgba::from_rgba(117, 192, 98, 1.0),
    Rgba::from_rgba(243, 77, 48, 1.0),
    Rgba::from_rgba(255, 209, 6, 1.0),
    Rgba::from_rgba(44, 41, 46, 1.0),
];

// ---- the toolbar's buildings ---------------------------------------------

/// `HUDBuildingsToolbar.primaryBuildings`.
pub const BUILDINGS_PRIMARY: [MetaBuilding; 14] = [
    MetaBuilding::ConstantProducer,
    MetaBuilding::GoalAcceptor,
    MetaBuilding::Belt,
    MetaBuilding::Balancer,
    MetaBuilding::UndergroundBelt,
    MetaBuilding::Miner,
    MetaBuilding::Block,
    MetaBuilding::Cutter,
    MetaBuilding::Rotator,
    MetaBuilding::Stacker,
    MetaBuilding::Mixer,
    MetaBuilding::Painter,
    MetaBuilding::Trash,
    MetaBuilding::ItemProducer,
];

/// `HUDWiresToolbar.primaryBuildings`.
pub const WIRES_PRIMARY: [MetaBuilding; 8] = [
    MetaBuilding::Wire,
    MetaBuilding::WireTunnel,
    MetaBuilding::ConstantSignal,
    MetaBuilding::LogicGate,
    MetaBuilding::VirtualProcessor,
    MetaBuilding::Analyzer,
    MetaBuilding::Comparator,
    MetaBuilding::Transistor,
];

/// `secondaryBuildings`, the same on both toolbars.
pub const SECONDARY: [MetaBuilding; 5] = [
    MetaBuilding::Storage,
    MetaBuilding::Reader,
    MetaBuilding::Lever,
    MetaBuilding::Filter,
    MetaBuilding::Display,
];

/// `filterBuildings`: what the game mode doesn't exclude.
fn filtered(mode: &GameMode, list: &[MetaBuilding]) -> Vec<MetaBuilding> {
    list.iter()
        .copied()
        .filter(|&b| !mode.is_building_excluded(b))
        .collect()
}

/// The primary row of the toolbar for `layer`: `HUDBuildingsToolbar`
/// shows on the regular layer, `HUDWiresToolbar` on the wires layer.
pub fn primary(mode: &GameMode, layer: Layer) -> Vec<MetaBuilding> {
    match layer {
        Layer::Regular => filtered(mode, &BUILDINGS_PRIMARY),
        Layer::Wires => filtered(mode, &WIRES_PRIMARY),
    }
}

/// The secondary row of the toolbar for `layer`.
pub fn secondary(mode: &GameMode) -> Vec<MetaBuilding> {
    filtered(mode, &SECONDARY)
}

/// Every building of the toolbar for `layer` (`allBuildings`: primary,
/// then secondary).
pub fn toolbar_buildings(mode: &GameMode, layer: Layer) -> Vec<MetaBuilding> {
    let mut all = primary(mode, layer);
    all.extend(secondary(mode));
    all
}

/// Building `index` of the toolbar for `layer`.
pub fn toolbar_entry(mode: &GameMode, layer: Layer, index: usize) -> MetaBuilding {
    toolbar_buildings(mode, layer)[index]
}

/// The index of a building on the toolbar for `layer`.
pub fn toolbar_index(mode: &GameMode, layer: Layer, building: MetaBuilding) -> Option<usize> {
    toolbar_buildings(mode, layer)
        .iter()
        .position(|&b| b == building)
}

/// The building a toolbar key selects on `layer` (`KEYMAPPINGS.buildings`,
/// `{id}_{layer}` first, then `{id}`): only the shown toolbar acts.
pub fn building_for_key(mode: &GameMode, layer: Layer, key: Key) -> Option<MetaBuilding> {
    let suffix = match layer {
        Layer::Regular => "regular",
        Layer::Wires => "wires",
    };
    toolbar_buildings(mode, layer).into_iter().find(|b| {
        let layered = format!("{}_{suffix}", b.id());
        bindings::building_key(&layered).or_else(|| bindings::building_key(b.id())) == Some(key)
    })
}

/// `inRequiredBuildings`: the buildings the editor can't lock.
pub fn in_required_buildings(building: MetaBuilding) -> bool {
    matches!(
        building,
        MetaBuilding::ConstantProducer | MetaBuilding::GoalAcceptor | MetaBuilding::Block
    )
}

/// `enumHubGoalRewardsToContentUnlocked`: the `building_tutorials` pictures
/// the level-complete screen shows (after `resources.scss` maps shared
/// pictures).
pub fn reward_pictures(reward: Reward) -> &'static [&'static str] {
    match reward {
        Reward::CutterAndTrash => &["cutter"],
        Reward::Rotator => &["rotator"],
        Reward::Painter => &["painter"],
        Reward::Mixer => &["mixer"],
        Reward::Stacker => &["stacker"],
        Reward::Balancer => &["balancer"],
        Reward::Tunnel => &["underground_belt"],
        Reward::RotatorCcw => &["rotator-ccw"],
        Reward::Rotator180 => &["rotator-rotate180"],
        Reward::MinerChainable => &["miner-chainable"],
        Reward::UndergroundBeltTier2 => &["underground_belt-tier2"],
        Reward::Splitter => &["balancer-splitter"],
        Reward::Merger => &["balancer-merger"],
        Reward::CutterQuad => &["cutter-quad"],
        Reward::PainterDouble => &["painter-double"],
        Reward::Storage => &["storage"],
        Reward::BeltReader => &["reader"],
        Reward::Display => &["display"],
        Reward::ConstantSignal => &["constant_signal"],
        Reward::LogicGates => &["logic_gate-and"],
        Reward::Filter => &["lever"],
        Reward::WiresPainterAndLevers => &["painter-quad"],
        Reward::VirtualProcessing
        | Reward::Freeplay
        | Reward::Blueprints
        | Reward::NoReward
        | Reward::NoRewardFreeplay
        | Reward::DemoEnd => &[],
    }
}

/// `getRomanNumber`.
pub fn roman(number: u64) -> String {
    if number > 49 {
        return number.to_string();
    }
    fn digit(d: u64, unit: &str, five: &str, ten: &str) -> String {
        match d {
            0 => String::new(),
            1..=3 => unit.repeat(d as usize),
            4 => format!("{unit}{five}"),
            9 => format!("{unit}{ten}"),
            _ => format!("{five}{}", digit(d - 5, unit, five, ten)),
        }
    }
    let n = number;
    "M".repeat((n / 1000) as usize)
        + &digit((n % 1000) / 100, "C", "D", "M")
        + &digit((n % 100) / 10, "X", "L", "C")
        + &digit(n % 10, "I", "V", "X")
}

/// JavaScript's `String(number)` for the numbers the HUD shows.
fn js_number(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e21 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

// ---- notifications -------------------------------------------------------

/// `enumNotificationType`: picks the icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationKind {
    Saved,
    Upgrade,
    Success,
    Info,
}

impl NotificationKind {
    fn icon(self) -> &'static str {
        match self {
            NotificationKind::Saved => "ui/notification_saved",
            NotificationKind::Upgrade => "ui/notification_upgrade",
            NotificationKind::Success => "ui/notification_success",
            NotificationKind::Info => "ui/notification_info",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Notification {
    pub text: String,
    pub kind: NotificationKind,
    pub shown_at: f64,
}

/// The level-complete screen while it shows.
#[derive(Debug, Clone)]
pub struct UnlockScreen {
    pub level: u64,
    pub reward: Reward,
    pub shown_at: f64,
    /// How long the button stays locked: 1.5 s, or none with hints off.
    pub delay: f64,
}

/// What the game has to do after a HUD click.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HudAction {
    /// `selectBuildingForPlacement`: select this building (or none).
    Select(Option<MetaBuilding>),
    /// The save button.
    Save,
    /// The settings button: `settingsMenu.show()`.
    OpenSettingsMenu,
    /// The stats button: `statistics.show()`.
    OpenStatistics,
    /// A waypoint click: `moveToWaypoint` (world pixels, zoom level,
    /// layer).
    MoveTo {
        center: [f32; 2],
        zoom: f32,
        layer: Layer,
    },
    /// A waypoint's edit button: `requestSaveMarker({ waypoint })`.
    EditWaypoint(usize),
    /// A click on the variants panel: `setVariant(variant)`.
    SetVariant(Variant),
    /// The shape viewer's copy button: `navigator.clipboard.writeText`.
    CopyShapeKey(Shape),
    /// The unlock screen's "next level" button: `requestClose`, which
    /// may follow up with an introduction dialog.
    LevelClosed,
    /// The editor locks (`true`) or unlocks a building on the toolbar.
    SetLocked(MetaBuilding, bool),
}

/// One building's cell on a toolbar.
#[derive(Debug, Clone, Copy)]
struct ToolbarCell {
    index: usize,
    building: MetaBuilding,
    rect: Rect,
    /// `.unlocked`: unlocked and not locked in the editor.
    unlocked: bool,
    /// Whether the icon takes clicks.
    clickable: bool,
    /// The editor's `.puzzle-lock` button above the cell, while it shows.
    lock: Option<Rect>,
}

/// Something the mouse can press.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Target {
    Toolbar(usize),
    /// The editor's lock button above a toolbar cell.
    ToolbarLock(usize),
    Menu(usize),
    Unpin(String),
    /// A pinned row that can be removed: takes the press, does nothing.
    PinnedRow,
    ShopClose,
    ShopBuy(UpgradeId),
    ShopPin(UpgradeId, usize),
    /// A requirement's `showInfo` button.
    ShopInfo(UpgradeId, usize),
    /// A pinned row's `infoButton`.
    PinnedInfo(usize),
    /// The shape viewer's close and copy buttons.
    ViewerClose,
    ViewerCopy,
    NextLevel,
    /// A row of the waypoint list (index into the save's waypoints).
    Waypoint(usize),
    /// A row's edit button.
    WaypointEdit(usize),
    /// The hub row's compass canvas: the row's handler is `targetOnly`,
    /// so a click there does nothing.
    WaypointCompass,
    /// A box of the placer's variants panel.
    Variant(Variant),
    /// A blocking overlay's background.
    Blocker,
}

/// The HUD's state.
#[derive(Debug, Clone)]
pub struct Hud {
    /// The regular game mode's parts (`RegularGameMode.additionalHudParts`:
    /// the shop, statistics, waypoints, pinned shapes, notifications, the
    /// game menu, the unlock screen, the keybinding overlay and the
    /// tutorial). The puzzle modes have none of them.
    pub regular: bool,
    pub shop_open: bool,
    /// When the shop last showed (its entrance) and last rendered its rows
    /// (`show()`, `rerenderFull()` after a purchase), which restarts their
    /// animations; taken at the first frame drawn.
    shop_shown_at: std::cell::Cell<Option<f64>>,
    shop_rendered_at: std::cell::Cell<Option<f64>>,
    /// Pin buttons clicked since the rows rendered, and when: each plays
    /// its `pinned` or `unpinned` animation.
    pin_clicked: Vec<(UpgradeId, usize, f64)>,
    /// When the shape viewer showed, taken at its first frame.
    viewer_shown_at: std::cell::Cell<Option<f64>>,
    /// The regular and the wires toolbar's slides, moved as drawn.
    toolbar_slides: [std::cell::Cell<Slide>; 2],
    /// `HUDShapeViewer`, while it shows.
    pub shape_viewer: Option<ShapeViewer>,
    pub unlock: Option<UnlockScreen>,
    pub notifications: Vec<Notification>,
    /// `lastSelectedIndex` of the regular and the wires toolbar.
    last_selected_index: [usize; 2],
    last_level: u64,
    /// `lastRenderAmount` of the shop button's badge.
    last_badge: usize,
    /// When the game was last saved (for the save button's animation).
    saved_at: Option<f64>,
    pressed: Option<Target>,
    /// Each button's hover and press transitions.
    fx: crate::press::Fx<Target>,
    /// The toolbar cells' `.selected` background transitions, by index.
    selected_fx: crate::press::Fx<usize>,
    /// `HUDInteractiveTutorial`'s current hint and when it last changed
    /// (real time), which restarts its GIF and its slide-in.
    tutorial: Option<(&'static str, f64)>,
    /// `currentCompassOpacity` of the hub waypoint's compass, eased each
    /// drawn frame.
    compass_opacity: std::cell::Cell<f32>,
    /// The `vignette` setting.
    pub vignette: bool,
    /// `body.uiHidden`, toggled by `toggleHud` (F2).
    pub ui_hidden: bool,
    /// The `offerHints` setting: the tutorial, the 1.5 s lock on the
    /// level-complete button, the shop and statistics hidden before level 3.
    pub offer_hints: bool,
    /// The dark theme (`html[data-theme="dark"]`): the HUD's
    /// `DarkThemeOverride` and `DarkThemeInvert` rules.
    pub dark: bool,
    /// The `compactBuildingInfo` setting.
    pub compact_building_info: bool,
    /// Where the variants panel was last drawn (it follows the placer).
    variant_rects: std::cell::RefCell<building_info::VariantRects>,
}

/// Viewport-derived sizes for one frame.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Ui {
    pub(crate) rem: f32,
    pub(crate) w: f32,
    pub(crate) h: f32,
}

impl Ui {
    pub(crate) fn new(viewport: [f32; 2]) -> Ui {
        Ui {
            rem: rem_for(viewport),
            w: viewport[0],
            h: viewport[1],
        }
    }

    pub(crate) fn r(&self, v: f32) -> f32 {
        v * self.rem
    }
}

/// `rect` (CSS pixels) with its edges on whole device pixels, as Chromium
/// paints a box's background.
pub(crate) fn pixel_snapped(rect: Rect, dpr: f32) -> Rect {
    let snap = |v: f32| (v * dpr).round() / dpr;
    let (x0, y0) = (snap(rect.x), snap(rect.y));
    Rect::new(
        x0,
        y0,
        snap(rect.x + rect.w) - x0,
        snap(rect.y + rect.h) - y0,
    )
}

/// A length as Blink stores it in layout (`LayoutUnit`): floored to
/// 1/64 of a pixel. Line heights and line boxes step by these.
pub(crate) fn layout_unit(v: f32) -> f32 {
    (v * 64.0).floor() / 64.0
}

/// A line of text in a CSS line box of height `line_h` starting at `top`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn text_line(
    canvas: &mut Canvas,
    text: &str,
    x: f32,
    top: f32,
    line_h: f32,
    size: f32,
    bold: bool,
    color: Rgba,
    align: Align,
) {
    let baseline = canvas.assets.font.dom_baseline(top, line_h, size);
    canvas.text(S, text, x, baseline, size, bold, color, align);
}

/// Breaks `text` into lines no wider than `max_w` (at `\n` and spaces).
pub(crate) fn wrap(canvas: &Canvas, text: &str, size: f32, bold: bool, max_w: f32) -> Vec<String> {
    let mut lines = Vec::new();
    for para in text.split('\n') {
        let mut line = String::new();
        for word in para.split(' ').filter(|w| !w.is_empty()) {
            let candidate = if line.is_empty() {
                word.to_string()
            } else {
                format!("{line} {word}")
            };
            if !line.is_empty() && canvas.measure(S, &candidate, size, bold) > max_w {
                lines.push(std::mem::take(&mut line));
                line = word.to_string();
            } else {
                line = candidate;
            }
        }
        lines.push(line);
    }
    lines
}

/// What a waypoint row starts with.
#[derive(Debug, Clone)]
enum WaypointKind {
    Hub,
    Label,
    Shape(Shape),
}

/// A laid-out row of the waypoint list.
#[derive(Debug, Clone)]
struct WaypointRow {
    layer: Layer,
    index: usize,
    text: String,
    kind: WaypointKind,
    /// Its share of the column's width, margins included.
    width: f32,
    rect: Rect,
}

/// A run of text in one style, placed on its line.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RichFragment {
    pub(crate) text: String,
    pub(crate) bold: bool,
    /// Inside `<link>` (a translation's link: an `<a>`, `$colorBlueBright`).
    pub(crate) link: bool,
    /// A `<kbd>` box (as text at 1rem has it: `text` is its key, drawn
    /// uppercase at 0.9rem in a box at least 1.2rem wide).
    pub(crate) kbd: bool,
    /// From the start of the line.
    pub(crate) x: f32,
}

/// Lays out upstream's hint markup (`<strong>`, `<br>`) the way a browser
/// fills a block `max_w` wide: words break at whitespace (collapsed),
/// `<br>` ends a line, and `<strong>` text is marked (drawn in blue, at
/// regular weight: see [`DOM_BOLD`]), as is `<link>` text (the anchor
/// `fillInLinkIntoTranslation` makes of it).
pub(crate) fn layout_rich_text(
    canvas: &Canvas,
    markup: &str,
    size: f32,
    max_w: f32,
) -> Vec<Vec<RichFragment>> {
    // A `<kbd>`: `padding: 0 0.3rem`, `min-width: 1.2rem`, 0.9rem text.
    layout_rich_text_kbd(canvas, markup, size, max_w, size * 0.9, size * 0.3)
}

/// [`layout_rich_text`] with `<kbd>` boxes of `kbd_size` text padded
/// `kbd_pad` on each side (at least 1.2rem wide).
pub(crate) fn layout_rich_text_kbd(
    canvas: &Canvas,
    markup: &str,
    size: f32,
    max_w: f32,
    kbd_size: f32,
    kbd_pad: f32,
) -> Vec<Vec<RichFragment>> {
    // Words: runs of styled pieces with no whitespace between them, each
    // with the style of the whitespace before it (`None` after a hyphen:
    // no space, but a line may break there). `None` is a `<br>`.
    type Word = (Vec<(String, bool, bool, bool)>, Option<bool>);
    let mut words: Vec<Option<Word>> = Vec::new();
    let mut bold = false;
    let mut word: Vec<(String, bool, bool, bool)> = Vec::new();
    let mut link = false;
    let mut space_bold = Some(false);
    let mut rest = markup;
    let flush = |word: &mut Vec<(String, bool, bool, bool)>,
                 words: &mut Vec<_>,
                 space_bold: Option<bool>| {
        if !word.is_empty() {
            words.push(Some((std::mem::take(word), space_bold)));
        }
    };
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix("<strong>") {
            bold = true;
            rest = r;
        } else if let Some(r) = rest.strip_prefix("</strong>") {
            bold = false;
            rest = r;
        } else if let Some(r) = rest
            .strip_prefix("<b>")
            .or_else(|| rest.strip_prefix("</b>"))
        {
            // Bold, which upstream's one regular face doesn't show.
            rest = r;
        } else if let Some(r) = rest.strip_prefix("<link>") {
            link = true;
            rest = r;
        } else if let Some(r) = rest.strip_prefix("</link>") {
            link = false;
            rest = r;
        } else if let Some(r) = rest.strip_prefix("<kbd>") {
            // One unbreakable box.
            let end = r.find("</kbd>").unwrap_or(r.len());
            word.push((r[..end].to_string(), bold, link, true));
            rest = r[end..].strip_prefix("</kbd>").unwrap_or(&r[end..]);
        } else if let Some(r) = rest
            .strip_prefix("<code class='keybinding'>")
            .or_else(|| rest.strip_prefix("<code class=\"keybinding\">"))
        {
            // `kbd, .keybinding` share one rule: the same box.
            let end = r.find("</code>").unwrap_or(r.len());
            word.push((r[..end].to_string(), bold, link, true));
            rest = r[end..].strip_prefix("</code>").unwrap_or(&r[end..]);
        } else if let Some(r) = rest.strip_prefix("<br>") {
            flush(&mut word, &mut words, space_bold);
            words.push(None);
            space_bold = Some(false);
            rest = r;
        } else {
            let c = rest.chars().next().unwrap();
            rest = &rest[c.len_utf8()..];
            if c.is_whitespace() {
                flush(&mut word, &mut words, space_bold);
                space_bold = Some(bold);
            } else {
                match word.last_mut() {
                    Some((t, b, l, false)) if *b == bold && *l == link => t.push(c),
                    _ => word.push((c.to_string(), bold, link, false)),
                }
                // A browser may break after a hyphen between letters.
                let after_letter = word
                    .iter()
                    .map(|(t, _, _, _)| t.chars().count())
                    .sum::<usize>()
                    > 1;
                if c == '-' && after_letter && rest.chars().next().is_some_and(char::is_alphabetic)
                {
                    flush(&mut word, &mut words, space_bold);
                    space_bold = None;
                }
            }
        }
    }
    flush(&mut word, &mut words, space_bold);
    // A `<br>` at the very end makes no line of its own.
    if matches!(words.last(), Some(None)) {
        words.pop();
    }

    let piece_w = |t: &str, b: bool, k: bool| {
        if k {
            (canvas.measure(S, &t.to_uppercase(), kbd_size, false) + 2.0 * kbd_pad)
                .max(kbd_pad * 4.0)
        } else {
            canvas.measure(S, t, size, DOM_BOLD && b)
        }
    };
    let mut lines = vec![Vec::new()];
    let mut x = 0.0;
    for w in words {
        let Some((pieces, space_bold)) = w else {
            lines.push(Vec::new());
            x = 0.0;
            continue;
        };
        let width: f32 = pieces.iter().map(|(t, b, _, k)| piece_w(t, *b, *k)).sum();
        let line_empty = lines.last().is_none_or(|l| l.is_empty());
        let space = match space_bold {
            Some(b) if !line_empty => canvas.measure(S, " ", size, DOM_BOLD && b),
            _ => 0.0,
        };
        if !line_empty && x + space + width > max_w {
            lines.push(Vec::new());
            x = 0.0;
        } else {
            x += space;
        }
        let line = lines.last_mut().unwrap();
        for (t, b, l, k) in pieces {
            let w = piece_w(&t, b, k);
            line.push(RichFragment {
                text: t,
                bold: b,
                link: l,
                kbd: k,
                x,
            });
            x += w;
        }
    }
    lines
}

/// Upstream's `ease-in-out` for keyframe segments.
pub(crate) fn ease(t: f32) -> f32 {
    crate::dialogs::ease_in_out(t)
}

/// Samples keyframes `(at, value)` (at in 0..1) with easing per segment.
pub(crate) fn keyframes(frames: &[(f32, f32)], t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    for pair in frames.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if t <= b.0 {
            let k = if b.0 > a.0 {
                (t - a.0) / (b.0 - a.0)
            } else {
                1.0
            };
            return a.1 + (b.1 - a.1) * ease(k);
        }
    }
    frames.last().map_or(0.0, |f| f.1)
}

/// A toolbar's slide (`transition: transform 120ms ease-in-out` between
/// its place and `translateY(10rem)` when not `.visible`): 0 in place,
/// 1 down. Starts down, as upstream attaches its class a frame in.
#[derive(Debug, Clone, Copy)]
struct Slide {
    shown: bool,
    at: f64,
    from: f32,
}

impl Default for Slide {
    fn default() -> Slide {
        Slide {
            shown: false,
            at: f64::NEG_INFINITY,
            from: 1.0,
        }
    }
}

impl Slide {
    fn offset(&self, now: f64) -> f32 {
        let to = if self.shown { 0.0 } else { 1.0 };
        self.from + (to - self.from) * ease(((now - self.at) / 0.12) as f32)
    }

    fn set(&mut self, shown: bool, now: f64) {
        if shown != self.shown {
            self.from = self.offset(now);
            self.shown = shown;
            self.at = now;
        }
    }
}

/// A pinned shape row (`HUDPinnedShapes` handle).
struct PinnedRow {
    key: String,
    shape: Option<Shape>,
    class: PinnedClass,
    throughput_only: bool,
    removable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PinnedClass {
    Goal,
    Blueprint,
    Plain,
}

/// The layout of one upgrade row in the shop.
struct UpgradeRow {
    id: UpgradeId,
    rect: Rect,
    /// `None` at the maximum level.
    requirements: Option<Vec<RequirementBox>>,
    buy: Rect,
}

struct RequirementBox {
    shape_key: &'static str,
    amount: f64,
    rect: Rect,
    pin: Rect,
    info: Rect,
}

struct ShopLayout {
    dialog: Rect,
    title_top: f32,
    close: Rect,
    rows: Vec<UpgradeRow>,
}

struct UnlockLayout {
    title_top: f32,
    subtitle_top: f32,
    desc_top: f32,
    desc_lines: Vec<Vec<RichFragment>>,
    images: Vec<Rect>,
    button: Rect,
}

/// What the HUD needs to know about the building placer.
#[derive(Debug, Clone, Copy, Default)]
pub struct Placing {
    /// The building picked for placement.
    pub current: Option<MetaBuilding>,
    /// `isDirectionLockActive`: the belt planner is drawing.
    pub belt_planner: bool,
    /// The `alwaysMultiplace` setting.
    pub always_multiplace: bool,
    /// `anythingSelectedOnMap`: the mass selector holds buildings.
    pub anything_selected: bool,
    /// The placer's current variant.
    pub variant: Variant,
    /// `blueprintPlacementActive`: a blueprint is held.
    pub blueprint_active: bool,
    /// `lastBlueprintAvailable`.
    pub last_blueprint: bool,
    /// The blueprint placer's cost display, while it shows.
    pub blueprint_cost: Option<crate::blueprint_placer::CostDisplay>,
}

/// One cell of a keybinding row.
#[derive(Debug, Clone, PartialEq)]
enum KbItem {
    Key(Key),
    LeftMouse,
    RightMouse,
    /// `DIVIDER_TOKEN`: a slanted line.
    Divider,
    /// `ADDER_TOKEN`: a plus sign.
    Plus,
}

/// The rows of `HUDKeybindingOverlay` whose condition holds, in order.
fn keybinding_rows(
    world: &World,
    placing: Placing,
    map_overview: bool,
) -> Vec<(Vec<KbItem>, String)> {
    use KbItem::*;
    use strings::keybindings_overlay as t;
    let building = if map_overview { None } else { placing.current };
    let blueprint = placing.blueprint_active;
    let any_placement = building.is_some() || blueprint;
    let planner_available = building.is_some_and(|b| b.has_direction_lock());
    let planner_active = !map_overview && placing.belt_planner;
    let stays = building.is_some_and(|b| b.stays_in_placement_mode());
    let wasd = [
        Key(bindings::map_move_up()),
        Key(bindings::map_move_left()),
        Key(bindings::map_move_down()),
        Key(bindings::map_move_right()),
    ];
    let mut rows = Vec::new();
    let mut add = |cond: bool, items: Vec<KbItem>, label| {
        if cond {
            rows.push((items, label));
        }
    };
    let mut with_mouse = vec![LeftMouse, Divider];
    with_mouse.extend(wasd.iter().cloned());
    add(!any_placement, with_mouse, t("moveMap"));
    add(any_placement, wasd.to_vec(), t("moveMap"));
    add(
        map_overview && !blueprint,
        vec![RightMouse],
        t("createMarker"),
    );
    add(any_placement, vec![RightMouse], t("stopPlacement"));
    add(
        !any_placement && !map_overview && !placing.anything_selected,
        vec![RightMouse],
        t("delete"),
    );
    add(
        !map_overview && !blueprint,
        vec![Key(bindings::pipette())],
        t("pipette"),
    );
    let selected = placing.anything_selected;
    add(
        !any_placement && !selected,
        vec![Key(bindings::mass_select_start()), Plus, LeftMouse],
        t("selectBuildings"),
    );
    add(any_placement, vec![LeftMouse], t("placeBuilding"));
    add(
        any_placement && !planner_active,
        vec![Key(bindings::rotate_while_placing())],
        t("rotateBuilding"),
    );
    add(
        planner_active,
        vec![Key(bindings::switch_direction_lock_side())],
        t("plannerSwitchSide"),
    );
    add(
        !blueprint && placing.last_blueprint,
        vec![Key(bindings::paste_last_blueprint())],
        t("pasteLastBlueprint"),
    );
    add(
        planner_available && !planner_active,
        vec![Key(bindings::lock_belt_direction())],
        t("lockBeltDirection"),
    );
    add(
        selected,
        vec![Key(bindings::confirm_mass_delete())],
        t("delete"),
    );
    add(selected, vec![Key(bindings::back())], t("clearSelection"));
    add(
        selected,
        vec![Key(bindings::mass_select_cut())],
        t("cutSelection"),
    );
    add(
        selected,
        vec![Key(bindings::mass_select_copy())],
        t("copySelection"),
    );
    add(
        selected,
        vec![Key(bindings::mass_select_clear())],
        t("clearBelts"),
    );
    add(
        world
            .hub_goals
            .is_reward_unlocked(Reward::WiresPainterAndLevers),
        vec![Key(bindings::switch_layers())],
        t("switchLayers"),
    );
    add(
        !placing.always_multiplace && any_placement && !stays,
        vec![Key(bindings::place_multiple())],
        t("placeMultiple"),
    );
    rows
}

impl Hud {
    pub fn new(world: &World) -> Hud {
        Hud {
            regular: !world.mode.is_puzzle(),
            shop_open: false,
            shop_shown_at: Default::default(),
            shop_rendered_at: Default::default(),
            pin_clicked: Vec::new(),
            viewer_shown_at: Default::default(),
            toolbar_slides: Default::default(),
            shape_viewer: None,
            unlock: None,
            notifications: Vec::new(),
            last_selected_index: [0; 2],
            last_level: world.hub_goals.level,
            last_badge: 0,
            saved_at: None,
            pressed: None,
            fx: Default::default(),
            selected_fx: Default::default(),
            tutorial: None,
            compass_opacity: std::cell::Cell::new(0.0),
            vignette: true,
            offer_hints: true,
            ui_hidden: false,
            dark: false,
            compact_building_info: false,
            variant_rects: Default::default(),
        }
    }

    /// `hasBlockingOverlayOpen()`.
    pub fn blocking_overlay_open(&self) -> bool {
        self.shop_open || self.unlock.is_some() || self.shape_viewer.is_some()
    }

    /// `signals.notification.dispatch(text, type)`.
    pub fn notify(&mut self, text: impl Into<String>, kind: NotificationKind, now: f64) {
        self.notifications.push(Notification {
            text: text.into(),
            kind,
            shown_at: now,
        });
    }

    /// `signals.gameSaved`: the notification and the save button's bounce.
    pub fn on_game_saved(&mut self, now: f64) {
        self.saved_at = Some(now);
        self.notify(
            strings::notification_game_saved(),
            NotificationKind::Saved,
            now,
        );
    }

    pub fn open_shop(&mut self) {
        if self.unlock.is_none() && !self.shop_open {
            self.shop_open = true;
            self.shop_shown_at.set(None);
            self.shop_rendered_at.set(None);
            self.pin_clicked.clear();
        }
    }

    /// Seconds since the shape viewer showed (its first frame is 0).
    fn viewer_since(&self, now: f64) -> f64 {
        let at = self.viewer_shown_at.get().unwrap_or(now);
        self.viewer_shown_at.set(Some(at));
        now - at
    }

    pub fn close_shop(&mut self) {
        self.shop_open = false;
    }

    /// Shop and statistics button visibility: `!offerHints || level >= 3`.
    fn shop_button_visible(&self, world: &World) -> bool {
        !self.offer_hints || world.hub_goals.level >= 3
    }

    /// Per-frame bookkeeping: the level-complete screen, the shop badge's
    /// notification and expiring notifications. `now` is real time in
    /// seconds.
    pub fn update(&mut self, world: &World, now: f64) {
        if !self.regular {
            return;
        }
        // storyGoalCompleted(level, reward) for each level just finished.
        let level = world.hub_goals.level;
        while self.last_level < level {
            let completed = self.last_level;
            self.last_level += 1;
            if completed == 0 {
                continue;
            }
            let index = completed as usize - 1;
            audio::play_ui(Sound::LevelComplete);
            if index >= REGULAR_MODE_LEVELS.len() {
                let text = strings::notification_freeplay_level_complete()
                    .replace("<level>", &completed.to_string());
                self.notify(text, NotificationKind::Success, now);
            } else {
                self.unlock = Some(UnlockScreen {
                    level: completed,
                    reward: REGULAR_MODE_LEVELS[index].reward,
                    shown_at: now,
                    delay: if self.offer_hints {
                        UNLOCK_BUTTON_DELAY
                    } else {
                        0.0
                    },
                });
                self.shop_open = false;
            }
        }
        self.last_level = level;

        // The shop button's badge (only while the button shows).
        if self.shop_button_visible(world) {
            let amount = world.hub_goals.available_upgrade_count();
            if amount > self.last_badge {
                audio::play_ui(Sound::BadgeNotification);
                self.notify(
                    strings::notification_new_upgrade(),
                    NotificationKind::Upgrade,
                    now,
                );
            }
            self.last_badge = amount;
        }

        self.notifications
            .retain(|n| n.shown_at + NOTIFICATION_SECONDS > now);

        // The interactive tutorial's TrackedState: a new hint restarts it.
        // (With hints off the game has no interactive tutorial.)
        let hint = shapez_sim::tutorial::current_hint(world).filter(|_| self.offer_hints);
        if self.tutorial.map(|t| t.0) != hint {
            self.tutorial = hint.map(|h| (h, now));
            if hint.is_some() {
                audio::play(Sound::TutorialStep);
            }
        }
    }

    /// The hint the interactive tutorial shows (`data-tutorial-step`).
    pub fn tutorial_step(&self) -> Option<&'static str> {
        self.tutorial.map(|t| t.0)
    }

    // ---- toolbar ---------------------------------------------------------

    /// The toolbar shows outside the map overview and blocking overlays.
    fn toolbar_visible(&self, map_overview: bool) -> bool {
        !map_overview && !self.blocking_overlay_open()
    }

    /// The cells of the toolbar. Secondary cells only while any secondary
    /// building is unlocked.
    fn toolbar_cells(&self, ui: &Ui, world: &World) -> (Vec<ToolbarCell>, Vec<Rect>) {
        Self::layer_toolbar_cells(ui, world, world.current_layer)
    }

    /// [`Hud::toolbar_cells`] of `layer`'s toolbar.
    fn layer_toolbar_cells(ui: &Ui, world: &World, layer: Layer) -> (Vec<ToolbarCell>, Vec<Rect>) {
        let all = toolbar_buildings(&world.mode, layer);
        let n = primary(&world.mode, layer).len();
        let editor = world.mode.is_editor();
        let mut cells = Vec::new();
        let mut rows = Vec::new();
        let gap = ui.r(0.2);
        let pad = ui.r(0.2);
        let mut layout_row = |range: std::ops::Range<usize>, size: f32, bottom: f32| {
            let widths: Vec<(usize, f32, bool)> = range
                .map(|i| {
                    let b = all[i];
                    // `!handle.puzzleLocked && getIsUnlocked`.
                    let unlocked = !world.mode.is_locked(b) && b.is_unlocked(&world.hub_goals);
                    (i, if unlocked { size } else { ui.r(2.5) }, unlocked)
                })
                .collect();
            let inner: f32 =
                widths.iter().map(|w| w.1).sum::<f32>() + gap * (widths.len() as f32 - 1.0);
            let outer = Rect::new(
                ui.w / 2.0 - (inner + 2.0 * pad) / 2.0,
                bottom - size - 2.0 * pad,
                inner + 2.0 * pad,
                size + 2.0 * pad,
            );
            let mut x = outer.x + pad;
            for (i, w, unlocked) in widths {
                let rect = Rect::new(x, outer.y + pad, w, size);
                let b = all[i];
                let lockable = editor && !in_required_buildings(b);
                // `.puzzle-lock`: 1.2rem, 1.5rem above the cell's top,
                // centered; styled only on unlocked cells.
                let lock = (lockable && unlocked).then(|| {
                    let side = ui.r(1.2);
                    Rect::new(
                        rect.x + rect.w / 2.0 - side / 2.0,
                        rect.y - ui.r(1.5),
                        side,
                        side,
                    )
                });
                cells.push(ToolbarCell {
                    index: i,
                    building: b,
                    rect,
                    unlocked,
                    // A locked `.editor` cell's icon still takes clicks.
                    clickable: unlocked || lockable,
                    lock,
                });
                x += w + gap;
            }
            rows.push(outer);
            outer.y
        };
        let primary_top = layout_row(0..n, ui.r(4.0), ui.h - ui.r(1.0));
        let secondary = secondary(&world.mode);
        let secondary_visible = secondary.iter().any(|b| b.is_unlocked(&world.hub_goals));
        if secondary_visible {
            layout_row(n..n + secondary.len(), ui.r(3.0), primary_top - ui.r(0.4));
        }
        (cells, rows)
    }

    /// `selectBuildingForPlacement` from the toolbar or a key: `None` when
    /// the toolbar is hidden or the building is locked (upstream plays an
    /// error sound), else the new selection (toggling off the current one).
    pub fn select_building(
        &mut self,
        world: &World,
        building: MetaBuilding,
        current: Option<MetaBuilding>,
        map_overview: bool,
    ) -> Option<HudAction> {
        if !self.toolbar_visible(map_overview) {
            return None;
        }
        if !building.is_unlocked(&world.hub_goals) {
            audio::play_ui(Sound::UiError);
            return None;
        }
        // A building locked in the editor unlocks instead.
        if world.mode.is_locked(building) {
            audio::play_ui(Sound::UiClick);
            return Some(HudAction::SetLocked(building, false));
        }
        audio::play_ui(Sound::UiClick);
        if current == Some(building) {
            Some(HudAction::Select(None))
        } else {
            Some(HudAction::Select(Some(building)))
        }
    }

    /// `toggleBuildingLock`: the editor's lock button above a cell. The
    /// three puzzle buildings can't be locked.
    fn toggle_building_lock(
        &self,
        world: &World,
        building: MetaBuilding,
        map_overview: bool,
    ) -> Option<HudAction> {
        if !self.toolbar_visible(map_overview) {
            return None;
        }
        if in_required_buildings(building) || !building.is_unlocked(&world.hub_goals) {
            audio::play_ui(Sound::UiError);
            return None;
        }
        audio::play_ui(Sound::UiClick);
        Some(HudAction::SetLocked(
            building,
            !world.mode.is_locked(building),
        ))
    }

    /// `onSelectedPlacementBuildingChanged`: remembers the index for Tab.
    pub fn on_selection_changed(&mut self, mode: &GameMode, building: Option<MetaBuilding>) {
        // Both toolbars hear the signal.
        for (t, layer) in [Layer::Regular, Layer::Wires].into_iter().enumerate() {
            if let Some(i) = building.and_then(|b| toolbar_index(mode, layer, b)) {
                self.last_selected_index[t] = i;
            }
        }
    }

    /// `cycleBuildings()`: the next unlocked, unselected primary building
    /// (backwards with `reverse`).
    pub fn cycle_buildings(
        &mut self,
        world: &World,
        current: Option<MetaBuilding>,
        reverse: bool,
        map_overview: bool,
    ) -> Option<HudAction> {
        if !self.toolbar_visible(map_overview) {
            return None;
        }
        let layer = world.current_layer;
        let row = primary(&world.mode, layer);
        let n = row.len() as i64;
        let dir = if reverse { -1 } else { 1 };
        let mut index = self.last_selected_index[layer as usize] as i64;
        for _ in 0..=row.len() {
            index = (index + dir).rem_euclid(n);
            let b = row[index as usize];
            // `handle.unlocked` includes the editor's lock.
            if Some(b) != current && !world.mode.is_locked(b) && b.is_unlocked(&world.hub_goals) {
                return self.select_building(world, b, current, map_overview);
            }
        }
        None
    }

    // ---- game menu -------------------------------------------------------

    /// The four menu buttons: (column, rect, visible).
    fn menu_buttons(&self, ui: &Ui, world: &World) -> [(Rect, bool); 4] {
        let size = ui.r(3.0);
        let gap = ui.r(0.6);
        let x0 = ui.w - ui.r(1.0) - (4.0 * size + 3.0 * gap);
        let y = ui.r(1.0);
        let shop = self.shop_button_visible(world);
        std::array::from_fn(|i| {
            (
                Rect::new(x0 + i as f32 * (size + gap), y, size, size),
                i >= 2 || shop,
            )
        })
    }

    // ---- pinned shapes ---------------------------------------------------

    fn pinned_rows(world: &World, extras: &SaveExtras) -> Vec<PinnedRow> {
        let goal = &world.hub_goals.current_goal;
        let goal_key = goal.definition.to_short_key();
        let mut rows = vec![PinnedRow {
            key: goal_key.clone(),
            shape: Some(goal.definition),
            class: PinnedClass::Goal,
            throughput_only: goal.throughput_only,
            removable: false,
        }];
        if world.hub_goals.is_reward_unlocked(Reward::Blueprints) {
            rows.push(PinnedRow {
                key: BLUEPRINT_SHAPE.into(),
                shape: Shape::parse(BLUEPRINT_SHAPE).ok(),
                class: PinnedClass::Blueprint,
                throughput_only: false,
                removable: false,
            });
        }
        for key in &extras.pinned_shapes {
            if *key != goal_key {
                rows.push(PinnedRow {
                    key: key.clone(),
                    shape: Shape::parse(key).ok(),
                    class: PinnedClass::Plain,
                    throughput_only: false,
                    removable: true,
                });
            }
        }
        rows
    }

    /// `findGoalValueForShape`.
    fn goal_for_shape(world: &World, key: &str) -> Option<f64> {
        let goals = &world.hub_goals;
        if key == goals.current_goal.definition.to_short_key() {
            return Some(goals.current_goal.required);
        }
        if key == BLUEPRINT_SHAPE {
            return None;
        }
        for id in UpgradeId::ALL {
            let tiers = &upgrades()[id.index()];
            let Some(tier) = tiers.get(goals.upgrade_level(id) as usize) else {
                continue;
            };
            if let Some(r) = tier.required.iter().find(|r| r.shape == key) {
                return Some(r.amount);
            }
        }
        None
    }

    /// `isShapePinned`.
    pub(crate) fn is_shape_pinned(world: &World, extras: &SaveExtras, key: &str) -> bool {
        key == world.hub_goals.current_goal.definition.to_short_key()
            || key == BLUEPRINT_SHAPE
            || extras.pinned_shapes.iter().any(|k| k == key)
    }

    /// `pinNewShape`.
    pub fn pin_shape(world: &World, extras: &mut SaveExtras, key: &str) {
        if key == world.hub_goals.current_goal.definition.to_short_key() {
            return;
        }
        if !extras.pinned_shapes.iter().any(|k| k == key) {
            extras.pinned_shapes.push(key.to_string());
        }
    }

    /// `unpinShape`.
    pub fn unpin_shape(extras: &mut SaveExtras, key: &str) {
        extras.pinned_shapes.retain(|k| k != key);
    }

    /// The rect of pinned row `i` (canvas, labels, markers).
    fn pinned_row_rect(ui: &Ui, i: usize) -> Rect {
        Rect::new(
            ui.r(0.9),
            ui.r(15.0) + i as f32 * ui.r(2.9),
            ui.r(2.5),
            ui.r(2.5),
        )
    }

    fn unpin_button_rect(ui: &Ui, row: Rect) -> Rect {
        Rect::new(row.x - ui.r(0.7), row.y + ui.r(0.3), ui.r(0.8), ui.r(0.8))
    }

    /// `.infoButton`: under the unpin button, on every row.
    fn pinned_info_rect(ui: &Ui, row: Rect) -> Rect {
        Rect::new(row.x - ui.r(0.7), row.y + ui.r(1.3), ui.r(0.8), ui.r(0.8))
    }

    // ---- shop ------------------------------------------------------------

    fn shop_layout(ui: &Ui, canvas: &Canvas, world: &World) -> ShopLayout {
        let r = |v: f32| ui.r(v);
        let content_w = r(50.0);
        let dialog_w = r(1.2) + content_w + r(1.0) + r(1.2);
        let row_h = r(8.5 + 1.0);
        let n = UpgradeId::ALL.len() as f32;
        let content_h = n * row_h + (n - 1.0) * r(0.4);
        let dialog_h = r(1.2) + r(2.1) + r(1.0) + content_h + r(1.2);
        let dialog = Rect::new(
            ((ui.w - dialog_w) / 2.0).round(),
            ((ui.h - dialog_h) / 2.0).round(),
            dialog_w,
            dialog_h,
        );
        let title_top = dialog.y + r(1.2);
        let close = Rect::new(
            dialog.x + dialog_w - r(1.2) - r(2.0),
            title_top + (r(2.1) - r(2.0)) / 2.0,
            r(2.0),
            r(2.0),
        );
        let content_top = title_top + r(2.1) + r(1.0);
        let content_left = dialog.x + r(1.2);
        let button_text = strings::shop_button_unlock().to_uppercase();
        let button_w = canvas.measure(S, &button_text, r(1.4), false) + r(2.0);
        let goals = &world.hub_goals;
        let rows = UpgradeId::ALL
            .iter()
            .enumerate()
            .map(|(i, &id)| {
                let rect = Rect::new(
                    content_left,
                    content_top + i as f32 * (row_h + r(0.4)),
                    content_w,
                    row_h,
                );
                let x0 = rect.x + r(1.0);
                let y0 = rect.y + r(0.5);
                let tier = upgrades()[id.index()].get(goals.upgrade_level(id) as usize);
                // Rows: 2rem, auto (empty), auto (the requirements, 6rem);
                // the 0.3rem left over is shared by the two auto rows.
                let (row3_top, row3_h) = match tier {
                    Some(_) => (y0 + r(2.35), r(6.15)),
                    None => {
                        let free = r(8.5) - r(2.0) - r(0.2) - r(2.4);
                        (y0 + r(2.1) + free / 2.0 + r(0.1), r(2.4) + free / 2.0)
                    }
                };
                let requirements = tier.map(|t| {
                    t.required
                        .iter()
                        .enumerate()
                        .map(|(k, req)| {
                            let rect = Rect::new(x0 + k as f32 * r(7.9), row3_top, r(7.0), r(6.0));
                            RequirementBox {
                                shape_key: req.shape,
                                amount: req.amount,
                                pin: Rect::new(
                                    rect.x + rect.w - r(0.2) - r(1.2),
                                    rect.y + r(0.2),
                                    r(1.2),
                                    r(1.2),
                                ),
                                // `button.showInfo`: 1.1rem, 1.7rem down,
                                // 0.25rem from the right.
                                info: Rect::new(
                                    rect.x + rect.w - r(0.25) - r(1.1),
                                    rect.y + r(1.7),
                                    r(1.1),
                                    r(1.1),
                                ),
                                rect,
                            }
                        })
                        .collect()
                });
                let buy = Rect::new(
                    x0 + r(48.0) - button_w,
                    row3_top + (row3_h - r(2.4)) / 2.0,
                    button_w,
                    r(2.4),
                );
                UpgradeRow {
                    id,
                    rect,
                    requirements,
                    buy,
                }
            })
            .collect();
        ShopLayout {
            dialog,
            title_top,
            close,
            rows,
        }
    }

    // ---- unlock screen ---------------------------------------------------

    fn unlock_layout(ui: &Ui, canvas: &Canvas, screen: &UnlockScreen) -> UnlockLayout {
        let r = |v: f32| ui.r(v);
        let title_top = r(3.0);
        let subtitle_top = title_top + r(2.4) + r(0.5);
        let desc_top = subtitle_top + r(1.7) + r(2.0);
        let desc_lines = layout_rich_text(
            canvas,
            &strings::reward_description_html(screen.reward),
            r(1.3),
            r(40.0),
        );
        let desc_h = desc_lines.len() as f32 * r(1.7);
        let images_top = desc_top + desc_h + r(1.5) + r(1.0);
        let pictures = reward_pictures(screen.reward);
        let images_w = pictures.len() as f32 * r(20.0);
        let images = (0..pictures.len())
            .map(|i| {
                Rect::new(
                    ui.w / 2.0 - images_w / 2.0 + i as f32 * r(20.0),
                    images_top,
                    r(20.0),
                    r(20.0),
                )
            })
            .collect::<Vec<_>>();
        let images_h = if pictures.is_empty() { 0.0 } else { r(20.0) };
        let button_text = strings::level_button_next().to_uppercase();
        let button_w = canvas.measure(S, &button_text, r(1.4), false) + r(2.0);
        let button = Rect::new(
            ui.w / 2.0 - button_w / 2.0,
            images_top + images_h + r(3.0),
            button_w,
            r(2.4),
        );
        UnlockLayout {
            title_top,
            subtitle_top,
            desc_top,
            desc_lines,
            images,
            button,
        }
    }

    fn unlock_button_ready(screen: &UnlockScreen, now: f64) -> bool {
        now - screen.shown_at >= screen.delay
    }

    // ---- input -----------------------------------------------------------

    /// What is under `pos`, if the HUD covers it there.
    #[allow(clippy::too_many_arguments)]
    fn target_at(
        &self,
        canvas: &Canvas,
        pos: [f32; 2],
        world: &World,
        extras: &SaveExtras,
        map_overview: bool,
        now: f64,
    ) -> Option<Target> {
        let ui = Ui::new(canvas.camera.viewport);
        let [x, y] = pos;
        if let Some(screen) = &self.unlock {
            let layout = Self::unlock_layout(&ui, canvas, screen);
            if layout.button.contains(x, y) && Self::unlock_button_ready(screen, now) {
                return Some(Target::NextLevel);
            }
            return Some(Target::Blocker);
        }
        // The shape viewer comes after the shop in the DOM, over it; both
        // are `.ingameDialog`s, which F2 leaves showing.
        if let Some(viewer) = &self.shape_viewer {
            let layout = viewer.layout(canvas, &ui);
            if layout.close.contains(x, y) {
                return Some(Target::ViewerClose);
            }
            if layout.copy.contains(x, y) {
                return Some(Target::ViewerCopy);
            }
            return Some(Target::Blocker);
        }
        if !self.ui_hidden
            && !map_overview
            && let Some((_, v)) = self
                .variant_rects
                .borrow()
                .iter()
                .find(|(r, _)| r.contains(x, y))
            && !self.shop_open
        {
            return Some(Target::Variant(*v));
        }
        if self.shop_open {
            let layout = Self::shop_layout(&ui, canvas, world);
            if layout.close.contains(x, y) {
                return Some(Target::ShopClose);
            }
            for row in &layout.rows {
                let Some(reqs) = &row.requirements else {
                    continue;
                };
                for (k, req) in reqs.iter().enumerate() {
                    if req.info.contains(x, y) {
                        return Some(Target::ShopInfo(row.id, k));
                    }
                    let is_goal =
                        req.shape_key == world.hub_goals.current_goal.definition.to_short_key();
                    if req.pin.contains(x, y) && !is_goal {
                        return Some(Target::ShopPin(row.id, k));
                    }
                }
                if row.buy.contains(x, y) && world.hub_goals.can_unlock_upgrade(row.id) {
                    return Some(Target::ShopBuy(row.id));
                }
            }
            return Some(Target::Blocker);
        }
        if self.ui_hidden {
            return None;
        }
        if !self.regular {
            if self.toolbar_visible(map_overview) {
                let (cells, _) = self.toolbar_cells(&ui, world);
                for cell in cells {
                    if cell.lock.is_some_and(|r| r.contains(x, y)) {
                        return Some(Target::ToolbarLock(cell.index));
                    }
                    if cell.clickable && cell.rect.contains(x, y) {
                        return Some(Target::Toolbar(cell.index));
                    }
                }
            }
            return None;
        }
        for (i, (rect, visible)) in self.menu_buttons(&ui, world).iter().enumerate() {
            if *visible && rect.contains(x, y) {
                return Some(Target::Menu(i));
            }
        }
        if self.toolbar_visible(map_overview) {
            let (cells, _) = self.toolbar_cells(&ui, world);
            for cell in cells {
                if cell.lock.is_some_and(|r| r.contains(x, y)) {
                    return Some(Target::ToolbarLock(cell.index));
                }
                if cell.clickable && cell.rect.contains(x, y) {
                    return Some(Target::Toolbar(cell.index));
                }
            }
        }
        for (i, row) in Self::pinned_rows(world, extras).iter().enumerate() {
            let rect = Self::pinned_row_rect(&ui, i);
            if row.shape.is_some() && Self::pinned_info_rect(&ui, rect).contains(x, y) {
                return Some(Target::PinnedInfo(i));
            }
            if !row.removable {
                continue;
            }
            let unpin = Self::unpin_button_rect(&ui, rect);
            if unpin.contains(x, y) {
                return Some(Target::Unpin(row.key.clone()));
            }
            // The whole row (canvas and labels) takes pointer events.
            let label_w = ui.r(6.0);
            let full = Rect::new(rect.x, rect.y, rect.w + ui.r(0.5) + label_w, rect.h);
            if full.contains(x, y) {
                return Some(Target::PinnedRow);
            }
        }
        for row in Self::waypoint_rows(&ui, canvas, extras) {
            if row.rect.contains(x, y) {
                if !matches!(row.kind, WaypointKind::Hub)
                    && Self::waypoint_edit_rect(&ui, row.rect, 1.0).contains(x, y)
                {
                    return Some(Target::WaypointEdit(row.index));
                }
                if matches!(row.kind, WaypointKind::Hub) && x < row.rect.x + ui.r(1.2) {
                    return Some(Target::WaypointCompass);
                }
                return Some(Target::Waypoint(row.index));
            }
        }
        None
    }

    /// The pointer moved: leaving the held button cancels its press, as
    /// `ClickDetector`'s `mouseout` does (coming back doesn't restore it).
    pub fn mouse_move(
        &mut self,
        canvas: &Canvas,
        pos: [f32; 2],
        world: &World,
        extras: &SaveExtras,
        map_overview: bool,
        now: f64,
    ) {
        if self.pressed.is_some()
            && self.target_at(canvas, pos, world, extras, map_overview, now) != self.pressed
        {
            self.pressed = None;
        }
    }

    /// A button's hover and press amounts this frame.
    fn fx(
        &self,
        target: Target,
        hovered: bool,
        timing: crate::press::Timing,
        now: f64,
    ) -> crate::press::Amounts {
        let pressed = self.pressed.as_ref() == Some(&target);
        self.fx.get(&target, hovered, pressed, timing, now)
    }

    /// A mouse press: `true` when the HUD took it (the map doesn't see it).
    pub fn mouse_down(
        &mut self,
        canvas: &Canvas,
        pos: [f32; 2],
        world: &World,
        extras: &SaveExtras,
        map_overview: bool,
        now: f64,
    ) -> bool {
        let target = self.target_at(canvas, pos, world, extras, map_overview, now);
        let taken = target.is_some();
        // `ClickDetector`'s default sound on the press; the toolbar's icons
        // (selecting plays its own), plain rows and backgrounds have none.
        if target.as_ref().is_some_and(|t| {
            !matches!(
                t,
                Target::Toolbar(_)
                    | Target::ToolbarLock(_)
                    | Target::PinnedRow
                    | Target::Blocker
                    | Target::WaypointCompass
            )
        }) {
            audio::play(Sound::UiClick);
        }
        self.pressed = target;
        taken
    }

    /// A mouse release: runs the click if it ends on what was pressed
    /// (`ClickDetector`). Returns what the game has to do.
    #[allow(clippy::too_many_arguments)]
    pub fn mouse_up(
        &mut self,
        canvas: &Canvas,
        pos: [f32; 2],
        world: &mut World,
        extras: &mut SaveExtras,
        current: Option<MetaBuilding>,
        map_overview: bool,
        now: f64,
    ) -> Option<HudAction> {
        let pressed = self.pressed.take()?;
        let here = self.target_at(canvas, pos, world, extras, map_overview, now)?;
        if here != pressed {
            return None;
        }
        match here {
            Target::Toolbar(i) => {
                let b = toolbar_entry(&world.mode, world.current_layer, i);
                self.select_building(world, b, current, map_overview)
            }
            Target::ToolbarLock(i) => {
                let b = toolbar_entry(&world.mode, world.current_layer, i);
                self.toggle_building_lock(world, b, map_overview)
            }
            Target::Menu(0) => {
                self.open_shop();
                None
            }
            Target::Menu(1) => Some(HudAction::OpenStatistics),
            Target::Menu(2) => Some(HudAction::Save),
            Target::Menu(3) => Some(HudAction::OpenSettingsMenu),
            // Statistics aren't ported yet.
            Target::Menu(_) => None,
            Target::Unpin(key) => {
                Self::unpin_shape(extras, &key);
                None
            }
            Target::Waypoint(i) => extras.waypoints.get(i).map(|w| HudAction::MoveTo {
                center: [w.center.x as f32, w.center.y as f32],
                zoom: w.zoom_level as f32,
                layer: w.layer,
            }),
            Target::WaypointEdit(i) => Some(HudAction::EditWaypoint(i)),
            Target::WaypointCompass => None,
            Target::ShopClose => {
                self.close_shop();
                None
            }
            Target::ShopBuy(id) => {
                if world.try_unlock_upgrade(id) {
                    audio::play(Sound::UnlockUpgrade);
                    self.shop_rendered_at.set(None);
                    self.pin_clicked.clear();
                }
                None
            }
            Target::ShopPin(id, k) => {
                let tier = upgrades()[id.index()].get(world.hub_goals.upgrade_level(id) as usize);
                if let Some(req) = tier.and_then(|t| t.required.get(k)) {
                    self.pin_clicked.retain(|c| (c.0, c.1) != (id, k));
                    self.pin_clicked.push((id, k, now));
                    if Self::is_shape_pinned(world, extras, req.shape) {
                        Self::unpin_shape(extras, req.shape);
                    } else {
                        Self::pin_shape(world, extras, req.shape);
                    }
                }
                None
            }
            Target::NextLevel => {
                self.unlock = None;
                Some(HudAction::LevelClosed)
            }
            Target::Variant(v) => Some(HudAction::SetVariant(v)),
            Target::ShopInfo(id, k) => {
                let tier = upgrades()[id.index()].get(world.hub_goals.upgrade_level(id) as usize);
                let shape = tier
                    .and_then(|t| t.required.get(k))
                    .and_then(|req| Shape::parse(req.shape).ok());
                self.shape_viewer = shape.map(ShapeViewer::new);
                self.viewer_shown_at.set(None);
                None
            }
            Target::PinnedInfo(i) => {
                let row = Self::pinned_rows(world, extras).into_iter().nth(i);
                if let Some(shape) = row.and_then(|r| r.shape) {
                    self.shape_viewer = Some(ShapeViewer::new(shape));
                    self.viewer_shown_at.set(None);
                }
                None
            }
            Target::ViewerClose => {
                self.shape_viewer = None;
                None
            }
            Target::ViewerCopy => self
                .shape_viewer
                .take()
                .map(|v| HudAction::CopyShapeKey(v.shape)),
            Target::PinnedRow | Target::Blocker => None,
        }
    }

    // ---- where things are (for tests and tools) ------------------------

    /// The toolbar cell of `building`, while the toolbar shows.
    pub fn toolbar_rect(
        &self,
        viewport: [f32; 2],
        world: &World,
        building: MetaBuilding,
        map_overview: bool,
    ) -> Option<Rect> {
        if !self.toolbar_visible(map_overview) {
            return None;
        }
        let index = toolbar_index(&world.mode, world.current_layer, building)?;
        let (cells, _) = self.toolbar_cells(&Ui::new(viewport), world);
        cells.into_iter().find(|c| c.index == index).map(|c| c.rect)
    }

    /// Game menu button `index` (0 shop, 1 statistics, 2 save, 3 settings).
    pub fn menu_rect(&self, viewport: [f32; 2], world: &World, index: usize) -> Rect {
        self.menu_buttons(&Ui::new(viewport), world)[index].0
    }

    /// The shop's buy button for `id`.
    pub fn shop_buy_rect(canvas: &Canvas, world: &World, id: UpgradeId) -> Rect {
        let ui = Ui::new(canvas.camera.viewport);
        let layout = Self::shop_layout(&ui, canvas, world);
        layout.rows[id.index()].buy
    }

    /// The info button of requirement `k` of `id` in the shop.
    pub fn shop_info_rect(canvas: &Canvas, world: &World, id: UpgradeId, k: usize) -> Option<Rect> {
        let ui = Ui::new(canvas.camera.viewport);
        let layout = Self::shop_layout(&ui, canvas, world);
        let row = layout.rows.into_iter().nth(id.index())?;
        Some(row.requirements?.get(k)?.info)
    }

    /// The info button of pinned row `index` (the goal is row 0).
    pub fn pinned_info_rect_at(viewport: [f32; 2], index: usize) -> Rect {
        let ui = Ui::new(viewport);
        Self::pinned_info_rect(&ui, Self::pinned_row_rect(&ui, index))
    }

    /// Waypoint `index`'s row in the list and its edit button.
    pub fn waypoint_row_rects(
        canvas: &Canvas,
        extras: &SaveExtras,
        index: usize,
    ) -> Option<(Rect, Rect)> {
        let ui = Ui::new(canvas.camera.viewport);
        let row = Self::waypoint_rows(&ui, canvas, extras)
            .into_iter()
            .find(|r| r.index == index)?;
        Some((row.rect, Self::waypoint_edit_rect(&ui, row.rect, 1.0)))
    }

    /// The level-complete screen's button.
    pub fn unlock_button_rect(&self, canvas: &Canvas) -> Option<Rect> {
        let ui = Ui::new(canvas.camera.viewport);
        let screen = self.unlock.as_ref()?;
        Some(Self::unlock_layout(&ui, canvas, screen).button)
    }

    // ---- drawing ---------------------------------------------------------

    /// Draws the HUD over the world.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        canvas: &mut Canvas,
        world: &World,
        extras: &SaveExtras,
        placing: Placing,
        mouse: Option<[f32; 2]>,
        map_overview: bool,
        now: f64,
    ) {
        let current = placing.current;
        let ui = Ui::new(canvas.camera.viewport);
        let hover = |rect: &Rect| mouse.is_some_and(|m| rect.contains(m[0], m[1]));
        let viewer_fx = |close: bool, rect: &Rect| {
            use crate::press::Timing;
            let (target, timing) = if close {
                (Target::ViewerClose, Timing::SLOW_HOVER)
            } else {
                (Target::ViewerCopy, Timing::STYLED)
            };
            self.fx(target, hover(rect), timing, now)
        };
        // `body.uiHidden` (F2) hides every part but the dialogs, the
        // settings menu and the level-complete screen.
        if self.ui_hidden {
            self.variant_rects.borrow_mut().clear();
            let viewer = self.shape_viewer.is_some();
            let under_viewer = |rect: &Rect| !viewer && hover(rect);
            if self.shop_open {
                self.draw_shop(canvas, &ui, world, extras, &under_viewer, now);
            }
            if let Some(v) = &self.shape_viewer {
                v.draw(canvas, &ui, self.dark, &viewer_fx, self.viewer_since(now));
            }
            if let Some(screen) = &self.unlock {
                self.draw_unlock(canvas, &ui, screen, &hover, now);
            }
            return;
        }
        // Parts under an overlay stay drawn (upstream never hides them; the
        // overlay dims and blurs them) but the overlay takes the pointer.
        let blocked = self.blocking_overlay_open();
        let under_mouse = mouse.filter(|_| !blocked);
        let under = |rect: &Rect| !blocked && hover(rect);
        // Upstream's HUD parts stack in DOM order: the toolbar comes before
        // the vignette, every game-mode part (pinned shapes, menu, shop, ...)
        // after it.
        // Both toolbars (`visibilityCondition`: no map overview, their
        // layer), each sliding up as it shows and down as it hides; the
        // one sliding away takes no pointer.
        for (slot, layer) in [Layer::Regular, Layer::Wires].into_iter().enumerate() {
            let mut slide = self.toolbar_slides[slot].get();
            let shown = !map_overview && world.current_layer == layer;
            slide.set(shown, now);
            self.toolbar_slides[slot].set(slide);
            let offset = slide.offset(now);
            if offset >= 1.0 {
                continue;
            }
            let start = canvas.list.len();
            let none = |_: &Rect| false;
            let hover: &dyn Fn(&Rect) -> bool = if shown { &under } else { &none };
            self.draw_toolbar(canvas, &ui, world, layer, current, hover, now);
            canvas.list.translate_from(start, 0.0, offset * ui.r(10.0));
        }
        if self.vignette {
            Self::draw_vignette(canvas, &ui);
        }
        // `HUDBuildingPlacer`'s info and variants panels (not in the map
        // overview).
        let rects = match current.filter(|_| !map_overview) {
            Some(meta) => building_info::draw(
                canvas,
                &ui,
                world,
                meta,
                placing.variant,
                self.compact_building_info,
                self.dark,
                under_mouse,
                &|v, hovered| {
                    self.fx(
                        Target::Variant(v),
                        hovered,
                        crate::press::Timing::STYLED,
                        now,
                    )
                },
            ),
            None => Vec::new(),
        };
        *self.variant_rects.borrow_mut() = rects;
        if let Some(cost) = placing.blueprint_cost.filter(|_| !self.regular) {
            crate::blueprint_placer::draw_cost(canvas, &ui, cost);
        }
        if !self.regular {
            return;
        }
        self.draw_pinned(canvas, &ui, world, extras, &under, now);
        self.draw_menu(canvas, &ui, world, &under, now);
        Self::draw_keybindings(
            canvas,
            &ui,
            world,
            placing,
            under_mouse,
            map_overview,
            self.dark,
        );
        self.draw_tutorial(canvas, &ui, now);
        self.draw_waypoints(canvas, &ui, extras, under_mouse, now);
        if let Some(cost) = placing.blueprint_cost {
            crate::blueprint_placer::draw_cost(canvas, &ui, cost);
        }
        let viewer = self.shape_viewer.is_some();
        let under_viewer = |rect: &Rect| !viewer && hover(rect);
        if self.shop_open {
            self.draw_shop(canvas, &ui, world, extras, &under_viewer, now);
        }
        if let Some(v) = &self.shape_viewer {
            v.draw(canvas, &ui, self.dark, &viewer_fx, self.viewer_since(now));
        }
        if let Some(screen) = &self.unlock {
            self.draw_unlock(canvas, &ui, screen, &hover, now);
        }
        self.draw_notifications(canvas, &ui, now);
    }

    /// `HUDKeybindingOverlay`: the key hints in the top left corner, the
    /// ones that apply right now. Laid out like its CSS: a column of
    /// `inline-grid` rows (0.2rem gaps, 0.3rem apart) inside a 0.3rem padded
    /// box at 1rem from the corner, faded to 10% while the mouse is over it.
    fn draw_keybindings(
        canvas: &mut Canvas,
        ui: &Ui,
        world: &World,
        placing: Placing,
        mouse: Option<[f32; 2]>,
        map_overview: bool,
        dark_theme: bool,
    ) {
        let rows = keybinding_rows(world, placing, map_overview);
        let key_font = ui.r(0.9);
        let label_font = ui.r(1.0);
        let plus_font = ui.r(1.3);
        let gap = ui.r(0.2);
        let item_w = |canvas: &Canvas, item: &KbItem| match item {
            KbItem::Key(k) => {
                (canvas.measure(S, &k.label(), key_font, false) + ui.r(0.6)).max(ui.r(1.2))
            }
            KbItem::LeftMouse | KbItem::RightMouse => ui.r(1.2),
            KbItem::Divider => 1.0 + ui.r(0.6),
            KbItem::Plus => canvas.measure(S, "+", plus_font, false),
        };
        // Layout first: the hover test needs the whole box.
        let left = ui.r(1.3);
        let mut top = ui.r(1.3);
        let mut laid = Vec::new();
        let mut max_w: f32 = 0.0;
        for (items, label) in &rows {
            let label = label.to_uppercase();
            let has_plus = items.iter().any(|i| matches!(i, KbItem::Plus));
            let row_h = if has_plus { ui.r(1.7) } else { ui.r(1.3) };
            let mut x = left;
            let mut placed = Vec::new();
            for item in items {
                let w = item_w(canvas, item);
                placed.push((item.clone(), x, w));
                x += w + gap;
            }
            let label_x = x + ui.r(0.5);
            let label_w = canvas.measure(S, &label, label_font, false);
            max_w = max_w.max(label_x + label_w - left);
            laid.push((placed, label, label_x, top, row_h));
            top += row_h + ui.r(0.3);
        }
        let bounds = Rect::new(ui.r(1.0), ui.r(1.0), max_w + ui.r(0.6), top - ui.r(1.0));
        let hovered = mouse.is_some_and(|m| bounds.contains(m[0], m[1]));
        let alpha = if hovered { 0.1 } else { 1.0 };
        let key_text = Rgba::hex(0x7d808a).with_alpha(alpha);
        // The labels and the plus: #333438, #fff in the dark theme.
        let dark = if dark_theme {
            Rgba::WHITE
        } else {
            Rgba::hex(0x333438)
        }
        .with_alpha(alpha);
        let white = Rgba::WHITE.with_alpha(alpha);
        for (placed, label, label_x, row_top, row_h) in laid {
            let mid = row_top + row_h / 2.0;
            for (item, x, w) in placed {
                match item {
                    KbItem::Key(_) | KbItem::LeftMouse | KbItem::RightMouse => {
                        let kbd = Rect::new(x, mid - ui.r(0.6), w, ui.r(1.2));
                        canvas.rounded_rect(S, kbd, ui.r(0.3), white);
                        match item {
                            KbItem::Key(k) => text_line(
                                canvas,
                                &k.label(),
                                x + w / 2.0,
                                kbd.y + ui.r(0.025),
                                ui.r(1.1),
                                key_font,
                                false,
                                key_text,
                                Align::Center,
                            ),
                            _ => {
                                let icon = if matches!(item, KbItem::LeftMouse) {
                                    "icons/mouse_left.png"
                                } else {
                                    "icons/mouse_right.png"
                                };
                                if let Some(region) = canvas.assets.ui_image(icon, 32, 32) {
                                    let size = kbd.w * 0.85;
                                    let (cx, cy) = kbd.center();
                                    canvas.sprite(
                                        S,
                                        &region,
                                        Rect::new(cx - size / 2.0, cy - size / 2.0, size, size),
                                        white,
                                    );
                                }
                            }
                        }
                    }
                    KbItem::Divider => {
                        // A 1px white line, 1rem tall, rotated by 10 degrees.
                        let cx = x + w / 2.0;
                        let h = ui.r(1.0);
                        let region = canvas.assets.white();
                        canvas.list.sprite_rotated(
                            S,
                            &region,
                            Rect::new(cx - 0.5, mid - h / 2.0, 1.0, h),
                            (cx, mid),
                            10f32.to_radians(),
                            white,
                        );
                    }
                    KbItem::Plus => text_line(
                        canvas,
                        "+",
                        x,
                        row_top,
                        ui.r(1.7),
                        plus_font,
                        false,
                        dark,
                        Align::Left,
                    ),
                }
            }
            text_line(
                canvas,
                &label,
                label_x,
                mid - ui.r(1.3) / 2.0,
                ui.r(1.3),
                label_font,
                false,
                dark,
                Align::Left,
            );
        }
    }

    /// `HUDVignetteOverlay` (the `vignette` setting, on by default):
    /// `vignette.lossless.png` stretched over the screen with
    /// `background-size: cover`, smoothed.
    fn draw_vignette(canvas: &mut Canvas, ui: &Ui) {
        let (iw, ih) = (192.0, 108.0);
        let Some(region) = canvas
            .assets
            .ui_image("vignette.lossless.png", iw as u32, ih as u32)
        else {
            return;
        };
        let scale = (ui.w / iw).max(ui.h / ih);
        let (w, h) = (iw * scale, ih * scale);
        canvas.list.sprite(
            S,
            &region,
            Rect::new((ui.w - w) / 2.0, (ui.h - h) / 2.0, w, h),
            Rgba::WHITE,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_toolbar(
        &self,
        canvas: &mut Canvas,
        ui: &Ui,
        world: &World,
        layer: Layer,
        current: Option<MetaBuilding>,
        hover: &dyn Fn(&Rect) -> bool,
        now: f64,
    ) {
        let (cells, rows) = Self::layer_toolbar_cells(ui, world, layer);
        // Dark: rgba(lightness($darkModeGameBackground, -15%), 0.95).
        let bg = if self.dark {
            Rgba::from_rgba(49, 52, 60, 0.95)
        } else {
            TOOLBAR_BG
        };
        for row in rows {
            canvas.rounded_rect(S, pixel_snapped(row, canvas.dpr), ui.r(0.6), bg);
        }
        // The building the current tutorial step points at.
        let pointed = match self.tutorial_step() {
            Some("1_1_extractor") => Some(MetaBuilding::Miner),
            Some("1_2_conveyor") => Some(MetaBuilding::Belt),
            Some("2_1_place_cutter") => Some(MetaBuilding::Cutter),
            Some("2_2_place_trash") => Some(MetaBuilding::Trash),
            _ => None,
        };
        use crate::press::{Timing, mix, scale_drawn};
        for cell in cells {
            let (e, rect) = (cell.building, cell.rect);
            let start = canvas.list.len();
            if cell.unlocked {
                let selected = Some(e) == current;
                let is_pointed = !selected && Some(e) == pointed;
                // `.icon`: `transition: all 0.12s ease-in-out` on
                // background-color and transform; `.pressed` is scale(0.9).
                let a = self.fx(
                    Target::Toolbar(cell.index),
                    hover(&rect),
                    Timing::EASED,
                    now,
                );
                let sel = self
                    .selected_fx
                    .get(&cell.index, selected, false, Timing::EASED, now)
                    .hover;
                if is_pointed {
                    self.draw_tutorial_highlight(canvas, ui, rect, now);
                } else {
                    let hover_bg = if self.dark {
                        Rgba::from_rgba(255, 255, 255, 0.07)
                    } else {
                        HOVER_BG
                    };
                    let bg = mix(
                        mix(hover_bg.with_alpha(0.0), hover_bg, a.hover),
                        SELECTED_BG,
                        sel,
                    );
                    if bg.0[3] > 0.001 {
                        canvas.rounded_rect(S, pixel_snapped(rect, canvas.dpr), ui.r(0.54), bg);
                    }
                }
                let size = rect.w * 0.7;
                let (cx, cy) = rect.center();
                canvas.named_centered(S, &format!("icons/{}", e.id()), cx, cy, size, 1.0);
                scale_drawn(canvas, start, rect, a.scale(0.9));
                // The editor's `.puzzle-lock`: half opaque under the mouse
                // over 0.12s; its `translateX(-50%) !important` keeps it
                // from shrinking when pressed.
                if let Some(lock) = cell.lock {
                    let la = self.fx(
                        Target::ToolbarLock(cell.index),
                        hover(&lock),
                        Timing::STYLED,
                        now,
                    );
                    let (lx, ly) = lock.center();
                    canvas.named_centered(
                        S,
                        "icons/locked",
                        lx,
                        ly,
                        lock.w * 0.9,
                        la.hover_mix(1.0, 0.5),
                    );
                }
            } else if cell.clickable {
                // A building locked in the editor: its own icon, faded,
                // with a plain hover (`rgba(22, 30, 68, 0.1)`) and the
                // default `.pressed` scale(0.98), neither transitioned.
                let a = self.fx(
                    Target::Toolbar(cell.index),
                    hover(&rect),
                    Timing::INSTANT,
                    now,
                );
                if a.hover > 0.5 {
                    canvas.rounded_rect(S, rect, 0.0, Rgba::from_rgba(22, 30, 68, 0.1));
                }
                let size = rect.w * 0.7;
                let (cx, cy) = rect.center();
                canvas.named_centered(S, &format!("icons/{}", e.id()), cx, cy, size, 0.15);
                scale_drawn(canvas, start, rect, a.scale(0.98));
            } else {
                let size = rect.w * 0.7;
                let (cx, cy) = rect.center();
                canvas.named_centered(S, "icons/locked", cx, cy, size, 0.15);
            }
        }
    }

    /// `HUDWaypoints`' list in the top right, laid out from its CSS: rows
    /// of 1rem text (`#333438` at 70%, 80% under the mouse) in a column at
    /// 4.5rem from the top and 1rem from the right, padded 0.5rem above,
    /// right and below. The hub's row (first, sorted) starts with the
    /// compass, the others with `icons/waypoint.png`, shape markers show
    /// the shape, and markers get an edit button.
    fn waypoint_rows(ui: &Ui, canvas: &Canvas, extras: &SaveExtras) -> Vec<WaypointRow> {
        let font = ui.r(1.0);
        // In the list's order (`sortWaypoints` runs when one is added or
        // renamed).
        let order = 0..extras.waypoints.len();
        let label = |i: usize| crate::waypoints::label(&extras.waypoints[i]);
        let mut rows = Vec::new();
        for i in order {
            let w = &extras.waypoints[i];
            let text = label(i);
            let shape = w
                .label
                .as_deref()
                .filter(|l| Shape::is_valid_short_key(l))
                .and_then(|l| Shape::parse(l).ok());
            let (kind, width, height) = if w.label.is_none() {
                let tw = canvas.measure(S, &text, font, DOM_BOLD);
                (WaypointKind::Hub, ui.r(1.3) + tw - ui.r(0.2), ui.r(1.3))
            } else if let Some(shape) = shape {
                (WaypointKind::Shape(shape), ui.r(1.1 + 1.5 + 1.4), ui.r(1.5))
            } else {
                let tw = canvas.measure(S, &text, font, DOM_BOLD);
                (WaypointKind::Label, ui.r(1.1) + tw + ui.r(1.4), ui.r(1.3))
            };
            rows.push(WaypointRow {
                index: i,
                text,
                layer: w.layer,
                kind,
                width,
                rect: Rect::new(0.0, 0.0, 0.0, height),
            });
        }
        let content_w = rows.iter().map(|r| r.width).fold(0.0, f32::max);
        let right = ui.w - ui.r(1.5);
        let left = right - content_w;
        let mut top = ui.r(5.0);
        for row in &mut rows {
            let x = if matches!(row.kind, WaypointKind::Hub) {
                left - ui.r(0.2)
            } else {
                left
            };
            row.rect = Rect::new(x, top, right - x, row.rect.h);
            top += row.rect.h + ui.r(0.1);
        }
        rows
    }

    /// A waypoint row's `.editButton`: 1rem square at the row's right end,
    /// centered on it, scaled by `scale`.
    fn waypoint_edit_rect(ui: &Ui, row: Rect, scale: f32) -> Rect {
        let b = ui.r(1.0) * scale;
        let cx = row.x + row.w - ui.r(1.0) / 2.0;
        let cy = row.y + row.h / 2.0;
        Rect::new(cx - b / 2.0, cy - b / 2.0, b, b)
    }

    fn draw_waypoints(
        &self,
        canvas: &mut Canvas,
        ui: &Ui,
        extras: &SaveExtras,
        mouse: Option<[f32; 2]>,
        now: f64,
    ) {
        // rerenderWaypointsCompass: the compass fades in once the camera is
        // more than 10 tiles (at zoom 1) from the hub.
        let center = canvas.camera.center;
        let distance = (center[0] * center[0] + center[1] * center[1]).sqrt();
        let visible = distance > 10.0 * 32.0 / canvas.camera.zoom;
        let target = if visible { 1.0 } else { 0.0 };
        let compass = self.compass_opacity.get();
        let compass = compass + (target - compass) * 0.08;
        self.compass_opacity.set(compass);

        let font = ui.r(1.0);
        let line_h = ui.r(1.3);
        // The list is inverted in the dark theme, shape canvases twice (so
        // not at all).
        let mut start = canvas.list.len();
        for row in Self::waypoint_rows(ui, canvas, extras) {
            let rect = row.rect;
            let row_start = canvas.list.len();
            let hovered = mouse.is_some_and(|m| rect.contains(m[0], m[1]));
            // `opacity: 0.7`, 0.8 under the mouse, and the default
            // `.pressed` scale(0.98), with `transition: all` (instant).
            let a = self.fx(
                Target::Waypoint(row.index),
                hovered,
                crate::press::Timing::INSTANT,
                now,
            );
            let alpha = a.hover_mix(0.7, 0.8);
            let color = PINNED_TEXT.with_alpha(alpha);
            let mid = rect.y + rect.h / 2.0;
            let text_top = mid - line_h / 2.0;
            match &row.kind {
                WaypointKind::Hub => {
                    // The 48px compass canvas, shown 1.2rem wide.
                    let size = ui.r(1.2);
                    let (cx, cy) = (rect.x + size / 2.0, mid);
                    if compass > 0.01 {
                        // `cameraPos.angle() + radians(45) + PI / 2`, where
                        // Vector.angle() is itself `atan2(y, x) + PI / 2`.
                        let angle = center[1].atan2(center[0])
                            + std::f32::consts::FRAC_PI_2
                            + std::f32::consts::FRAC_PI_4
                            + std::f32::consts::FRAC_PI_2;
                        let s = size * 30.0 / 48.0;
                        let region = canvas.assets.sprite("misc/hub_direction_indicator");
                        canvas.list.sprite_rotated(
                            S,
                            &region,
                            Rect::new(cx - s / 2.0, cy - s / 2.0, s, s),
                            (cx, cy),
                            angle,
                            Rgba::WHITE.with_alpha(alpha * compass),
                        );
                    }
                    if 1.0 - compass > 0.01 {
                        canvas.named_centered(
                            S,
                            "misc/waypoint",
                            cx,
                            cy,
                            size * 0.7,
                            alpha * (1.0 - compass),
                        );
                    }
                    text_line(
                        canvas,
                        &row.text,
                        rect.x + ui.r(1.3),
                        text_top,
                        line_h,
                        font,
                        DOM_BOLD,
                        color,
                        Align::Left,
                    );
                }
                WaypointKind::Label | WaypointKind::Shape(_) => {
                    let icon = ui.r(0.8);
                    let px = icon.round().max(1.0) as u32;
                    let file = match row.layer {
                        Layer::Regular => "icons/waypoint.png",
                        Layer::Wires => "icons/waypoint_wires.png",
                    };
                    if let Some(region) = canvas.assets.ui_image(file, px, px) {
                        canvas.sprite(
                            S,
                            &region,
                            Rect::new(rect.x, mid - icon / 2.0, icon, icon),
                            Rgba::WHITE.with_alpha(alpha),
                        );
                    }
                    match &row.kind {
                        WaypointKind::Shape(shape) => {
                            if self.dark {
                                canvas.list.invert_from(start);
                            }
                            let size = ui.r(1.5);
                            canvas.shape(
                                S,
                                shape,
                                rect.x + ui.r(1.1) + size / 2.0,
                                mid,
                                size,
                                alpha,
                            );
                            start = canvas.list.len();
                        }
                        _ => text_line(
                            canvas,
                            &row.text,
                            rect.x + ui.r(1.1),
                            text_top,
                            line_h,
                            font,
                            DOM_BOLD,
                            color,
                            Align::Left,
                        ),
                    }
                    // The edit button: edit_key.png at 70% of 1rem,
                    // `scale(1.5)` under the mouse.
                    // `transition: transform 0.04s ease-in-out`; held,
                    // `.pressed`'s scale(0.98) beats the hover's.
                    let plain = Self::waypoint_edit_rect(ui, rect, 1.0);
                    let grow = mouse.is_some_and(|m| plain.contains(m[0], m[1]));
                    let e = self.fx(
                        Target::WaypointEdit(row.index),
                        grow,
                        crate::press::Timing {
                            hover: 0.04,
                            press: 0.04,
                        },
                        now,
                    );
                    let k = e.hover_mix(1.0, 1.5);
                    let b = Self::waypoint_edit_rect(ui, rect, k + (0.98 - k) * e.press);
                    let s = b.w * 0.7;
                    let px = s.round().max(1.0) as u32;
                    if let Some(region) = canvas.assets.ui_image("icons/edit_key.png", px, px) {
                        let (bx, by) = (b.x + b.w / 2.0, b.y + b.h / 2.0);
                        canvas.sprite(
                            S,
                            &region,
                            Rect::new(bx - s / 2.0, by - s / 2.0, s, s),
                            Rgba::WHITE.with_alpha(alpha),
                        );
                    }
                }
            }
            crate::press::scale_drawn(canvas, row_start, rect, a.scale(0.98));
        }
        if self.dark {
            canvas.list.invert_from(start);
        }
    }

    /// The toolbar button the tutorial points at: a green glow
    /// (`box-shadow: 0 0 1rem 0.5rem rgba(74, 237, 134, 0.5)`), a green
    /// background, and `tutorial_arrow.png` bobbing above it (`translateY`
    /// 0 to 20% and back each second).
    fn draw_tutorial_highlight(&self, canvas: &mut Canvas, ui: &Ui, rect: Rect, now: f64) {
        let green = Rgba::from_rgba(74, 237, 134, 0.5);
        // The box and its shadow meet on a pixel edge, as Chromium snaps
        // a box's background and shadow to whole pixels (between pixels
        // the two overlap and leave a bright rim).
        let rect = pixel_snapped(rect, canvas.dpr);
        let (shadow, margin) =
            canvas
                .assets
                .box_shadow(rect.w, rect.h, ui.r(0.6), ui.r(0.5), ui.r(1.0), 0.0);
        canvas.sprite(
            S,
            &shadow,
            Rect::new(
                rect.x - margin,
                rect.y - margin,
                shadow.w as f32,
                shadow.h as f32,
            ),
            green,
        );
        canvas.rounded_rect(S, rect, ui.r(0.6), green);
        let since = self.tutorial.map_or(0.0, |t| now - t.1);
        let k = keyframes(&[(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)], (since % 1.0) as f32);
        let size = ui.r(2.5);
        let px = size.round().max(1.0) as u32;
        if let Some(arrow) = canvas.assets.ui_image("icons/tutorial_arrow.png", px, px) {
            // Laid out on whole pixels, then moved by the animation.
            let (cx, _) = rect.center();
            let snap = |v: f32| (v * canvas.dpr).round() / canvas.dpr;
            let left = snap(cx - size / 2.0);
            let top = snap(rect.y - size) + 0.2 * size * k;
            canvas.sprite(S, &arrow, Rect::new(left, top, size, size), Rgba::WHITE);
        }
    }

    /// `HUDInteractiveTutorial`: the panel in the bottom left with the
    /// current hint and its looping GIF. Laid out from its CSS: 15rem wide
    /// plus 0.7rem padding, 1rem from the left, 5rem from the bottom on
    /// screens narrower than 1430px (else 1rem), sliding out and back in
    /// (`translateX(-100%)` at 50% of 0.5s) when the hint changes.
    fn draw_tutorial(&self, canvas: &mut Canvas, ui: &Ui, now: f64) {
        let Some((hint, since)) = self.tutorial else {
            return;
        };
        let Some(text) = strings::interactive_tutorial::hint(hint) else {
            return;
        };
        let font = ui.r(1.0);
        let line_h = ui.r(1.3);
        let pad = ui.r(0.7);
        let inner_w = ui.r(15.0);
        let lines = layout_rich_text(canvas, &text, font, inner_w);
        let gif = ui.r(15.0);
        let h = pad + line_h + lines.len() as f32 * line_h + ui.r(0.5) + gif + pad;
        let bottom = if ui.w < 1430.0 { ui.r(5.0) } else { ui.r(1.0) };
        let w = inner_w + 2.0 * pad;
        let t = ((now - since) / 0.5) as f32;
        let slide = if t < 1.0 {
            keyframes(&[(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)], t) * w
        } else {
            0.0
        };
        let x = ui.r(1.0) - slide;
        let y = ui.h - bottom - h;
        canvas.rounded_rect(
            S,
            Rect::new(x, y, w, h),
            ui.r(0.6),
            Rgba::from_rgba(51, 52, 59, 0.9),
        );
        let mut top = y + pad;
        text_line(
            canvas,
            &strings::interactive_tutorial::title().to_uppercase(),
            x + pad,
            top,
            line_h,
            font,
            false,
            Rgba::WHITE.with_alpha(0.5),
            Align::Left,
        );
        top += line_h;
        for line in &lines {
            for frag in line {
                let color = if frag.bold { BLUE } else { Rgba::hex(0xeeeeee) };
                text_line(
                    canvas,
                    &frag.text,
                    x + pad + frag.x,
                    top,
                    line_h,
                    font,
                    DOM_BOLD,
                    color,
                    Align::Left,
                );
            }
            top += line_h;
        }
        top += ui.r(0.5);
        let px = gif.round().max(1.0) as u32;
        let rel = format!("interactive_tutorial.noinline/{hint}.gif");
        if let Some(frame) = canvas
            .assets
            .ui_gif_frame(&rel, px, ui.r(0.6), (now - since) * 1000.0)
        {
            canvas.sprite(S, &frame, Rect::new(x + pad, top, gif, gif), Rgba::WHITE);
        }
    }

    fn draw_menu(
        &self,
        canvas: &mut Canvas,
        ui: &Ui,
        world: &World,
        hover: &dyn Fn(&Rect) -> bool,
        now: f64,
    ) {
        let badge = world.hub_goals.available_upgrade_count();
        let icons = [
            "ui/shop",
            "ui/statistics",
            "ui/save",
            "ui/settings_menu_settings",
        ];
        for (i, (rect, visible)) in self.menu_buttons(ui, world).iter().enumerate() {
            if !visible {
                continue;
            }
            let has_badge = i == 0 && badge > 0;
            // `opacity: 0.7`, 0.9 under the mouse, over 0.12s with the
            // transform; `.pressed` is `scale(0.9) !important`, which beats
            // the badge's and the save button's animations while held.
            let a = self.fx(
                Target::Menu(i),
                hover(rect),
                crate::press::Timing::EASED,
                now,
            );
            let mut opacity = a.hover_mix(0.7, 0.9);
            let mut icon = icons[i];
            let mut scale = 1.0;
            let mut angle = 0.0;
            if has_badge {
                icon = "ui/shop_active";
                opacity = 0.9;
                // Pulses: scale(1.3) rotate(6deg) at 50% of 0.8s.
                let t = ((now % 0.8) / 0.8) as f32;
                let k = keyframes(&[(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)], t);
                scale = 1.0 + 0.3 * k;
                angle = 6f32.to_radians() * k;
            }
            if i == 2
                && let Some(at) = self.saved_at
            {
                // The save button's bounce (MakeAnimationWrappedEvenOdd).
                let t = ((now - at) / 0.5) as f32;
                if t < 1.0 {
                    scale = keyframes(
                        &[(0.0, 1.0), (0.7, 1.5), (0.85, 0.9), (0.9, 1.1), (1.0, 1.0)],
                        t,
                    );
                    angle = 20f32.to_radians()
                        * keyframes(&[(0.0, 0.0), (0.7, 1.0), (0.85, 0.0), (1.0, 0.0)], t);
                    opacity *= keyframes(&[(0.0, 1.0), (0.7, 0.2), (0.85, 1.0), (1.0, 1.0)], t);
                }
            }
            scale += (0.9 - scale) * a.press;
            angle *= 1.0 - a.press;
            let start = canvas.list.len();
            let (cx, cy) = rect.center();
            let size = rect.w * 0.7 * scale;
            let region = canvas.assets.sprite(icon);
            canvas.list.sprite_rotated(
                S,
                &region,
                Rect::new(cx - size / 2.0, cy - size / 2.0, size, size),
                (cx, cy),
                angle,
                Rgba::WHITE.with_alpha(opacity),
            );
            if has_badge {
                text_line(
                    canvas,
                    &badge.to_string(),
                    cx,
                    cy - ui.r(1.7) / 2.0,
                    ui.r(1.7),
                    ui.r(1.3) * scale,
                    false,
                    BODY_TEXT,
                    Align::Center,
                );
            }
            if self.dark {
                canvas.list.invert_from(start);
            }
        }
    }

    fn draw_pinned(
        &self,
        canvas: &mut Canvas,
        ui: &Ui,
        world: &World,
        extras: &SaveExtras,
        hover: &dyn Fn(&Rect) -> bool,
        now: f64,
    ) {
        use crate::press::{Timing, scale_drawn};
        for (i, row) in Self::pinned_rows(world, extras).iter().enumerate() {
            let rect = Self::pinned_row_rect(ui, i);
            let (value, formatted) = if row.throughput_only {
                let rate = row.shape.as_ref().map_or(0.0, |s| {
                    world
                        .analytics
                        .current_shape_rate_raw(shapez_sim::analytics::DataSource::Delivered, s)
                        as f64
                        / shapez_sim::analytics::ANALYTICS_SLICE_DURATION_SECONDS
                });
                (
                    rate,
                    strings::shapes_per_second().replace("<shapes>", &js_number(rate)),
                )
            } else {
                let stored = world.hub_goals.stored_shapes.get(&row.key) as f64;
                (stored, format_big_number(stored))
            };
            let goal = Self::goal_for_shape(world, &row.key);
            let completed = goal.is_some_and(|g| g != 0.0 && value > g);
            let alpha = if completed { 0.5 } else { 1.0 };
            let color = if self.dark {
                Rgba::hex(0xeeeeee)
            } else {
                PINNED_TEXT
            }
            .with_alpha(alpha);
            if let Some(shape) = &row.shape {
                let (cx, cy) = rect.center();
                canvas.shape(S, shape, cx, cy, rect.w, alpha);
            }
            let label_x = rect.x + rect.w + ui.r(0.5);
            // amountLabel: bold, 0.9rem box at the bottom of the first half.
            text_line(
                canvas,
                &formatted,
                label_x,
                rect.y + ui.r(0.8) - ui.r(1.3) / 2.0,
                ui.r(1.3),
                ui.r(1.0),
                DOM_BOLD,
                color,
                Align::Left,
            );
            if let Some(g) = goal {
                text_line(
                    canvas,
                    &format!("/{}", format_big_number(g)),
                    label_x,
                    rect.y + ui.r(1.7) - ui.r(1.3) / 2.0,
                    ui.r(1.3),
                    ui.r(0.7),
                    false,
                    color.with_alpha(alpha * 0.9),
                    Align::Left,
                );
            }
            let marker = match (row.class, self.dark) {
                (PinnedClass::Goal, false) => Some("ui/current_goal_marker"),
                (PinnedClass::Goal, true) => Some("ui/current_goal_marker_inverted"),
                (PinnedClass::Blueprint, false) => Some("ui/blueprint_marker"),
                (PinnedClass::Blueprint, true) => Some("ui/blueprint_marker_inverted"),
                (PinnedClass::Plain, _) => None,
            };
            if let Some(marker) = marker {
                let size = ui.r(0.8);
                canvas.named_centered(
                    S,
                    marker,
                    rect.x - ui.r(0.7) + size / 2.0,
                    rect.y + ui.r(0.4) + size / 2.0,
                    size * 0.9,
                    alpha,
                );
            }
            if row.removable {
                let b = Self::unpin_button_rect(ui, rect);
                let (cx, cy) = b.center();
                let start = canvas.list.len();
                // `opacity 0.12s ease-in-out`, 0.7 to 0.8; the default
                // `.pressed` scale(0.98) at once.
                let a = self.fx(
                    Target::Unpin(row.key.clone()),
                    hover(&b),
                    Timing::STYLED,
                    now,
                );
                let opacity = a.hover_mix(0.7, 0.8);
                canvas.named_centered(S, "ui/unpin_shape", cx, cy, b.w * 0.8, opacity * alpha);
                if self.dark {
                    canvas.list.invert_from(start);
                }
                scale_drawn(canvas, start, b, a.scale(0.98));
            }
            if row.shape.is_some() {
                let b = Self::pinned_info_rect(ui, rect);
                let (cx, cy) = b.center();
                let start = canvas.list.len();
                let a = self.fx(Target::PinnedInfo(i), hover(&b), Timing::STYLED, now);
                let opacity = a.hover_mix(0.7, 0.8);
                canvas.named_centered(S, "ui/info_button", cx, cy, b.w * 0.95, opacity * alpha);
                if self.dark {
                    canvas.list.invert_from(start);
                }
                scale_drawn(canvas, start, b, a.scale(0.98));
            }
        }
    }

    /// A full-screen `background: <color> dialog_bg_pattern.png top left /
    /// 1rem repeat`.
    pub(crate) fn draw_dialog_pattern(canvas: &mut Canvas, ui: &Ui, color: Rgba) {
        canvas.fill(S, Rect::new(0.0, 0.0, ui.w, ui.h), color);
        let tile = (ui.r(1.0) * canvas.dpr).round().max(1.0) as u32;
        const TILES: u32 = 16;
        if let Some(pattern) = canvas
            .assets
            .ui_image_tiled("dialog_bg_pattern.png", tile, TILES)
        {
            let step = tile as f32 / canvas.dpr * TILES as f32;
            let mut y = 0.0;
            while y < ui.h {
                let mut x = 0.0;
                while x < ui.w {
                    canvas.sprite(S, &pattern, Rect::new(x, y, step, step), Rgba::WHITE);
                    x += step;
                }
                y += step;
            }
        }
    }

    pub(crate) fn styled_button(
        canvas: &mut Canvas,
        ui: &Ui,
        rect: Rect,
        text: &str,
        bg: Rgba,
        opacity: f32,
    ) {
        canvas.rounded_rect(S, rect, ui.r(0.48), bg.with_alpha(opacity));
        text_line(
            canvas,
            &text.to_uppercase(),
            rect.x + rect.w / 2.0,
            rect.y + ui.r(0.3),
            ui.r(1.8),
            ui.r(1.4),
            false,
            Rgba::WHITE.with_alpha(opacity),
            Align::Center,
        );
    }

    fn draw_shop(
        &self,
        canvas: &mut Canvas,
        ui: &Ui,
        world: &World,
        extras: &SaveExtras,
        hover: &dyn Fn(&Rect) -> bool,
        now: f64,
    ) {
        let r = |v: f32| ui.r(v);
        let shown_at = self.shop_shown_at.get().unwrap_or(now);
        self.shop_shown_at.set(Some(shown_at));
        let rendered_at = self.shop_rendered_at.get().unwrap_or(now);
        self.shop_rendered_at.set(Some(rendered_at));
        let (k, element, inner_fade) = crate::dialogs::entrance(now - shown_at);
        // `.ingameDialog.visible { backdrop-filter: blur(0.3rem) }`.
        canvas.backdrop_blur(Rect::new(0.0, 0.0, ui.w, ui.h), r(0.3));
        let dark = self.dark;
        let (modal, inner) = if dark {
            (DARK_MODAL_BG, DARK_DIALOG_BG)
        } else {
            (MODAL_BG, Rgba::WHITE)
        };
        canvas.fill(
            S,
            Rect::new(0.0, 0.0, ui.w, ui.h),
            modal.with_alpha(k * element),
        );
        let layout = Self::shop_layout(ui, canvas, world);
        let inner_start = canvas.list.len();
        canvas.rounded_rect(S, layout.dialog, r(0.6), inner);
        // The title and its close button are inverted in the dark theme.
        let title_start = canvas.list.len();
        text_line(
            canvas,
            &strings::shop_title().to_uppercase(),
            layout.dialog.x + r(1.2),
            layout.title_top,
            r(2.1),
            r(1.9),
            false,
            BODY_TEXT,
            Align::Left,
        );
        use crate::press::{Timing, scale_drawn};
        // `.closeButton`: 0.7, 0.4 under the mouse over 0.2s; pressed
        // scale(0.98) at once.
        let ca = self.fx(
            Target::ShopClose,
            hover(&layout.close),
            Timing::SLOW_HOVER,
            now,
        );
        let close_start = canvas.list.len();
        let (cx, cy) = layout.close.center();
        canvas.named_centered(
            S,
            "ui/close",
            cx,
            cy,
            layout.close.w * 0.8,
            ca.hover_mix(0.7, 0.4),
        );
        scale_drawn(canvas, close_start, layout.close, ca.scale(0.98));
        if dark {
            canvas.list.invert_from(title_start);
        }

        let goals = &world.hub_goals;
        let goal_key = goals.current_goal.definition.to_short_key();
        for row in &layout.rows {
            let row_bg = if dark {
                DARK_CONTROLS_BG
            } else {
                Rgba::hex(0xeeeeee)
            };
            canvas.rounded_rect(S, row.rect, r(0.6), row_bg);
            let x0 = row.rect.x + r(1.0);
            let y0 = row.rect.y + r(0.5);
            let level = goals.upgrade_level(row.id);
            let current = world.improvements.get(row.id);

            // Title: the tier pill, then the name.
            let tier_text = strings::shop_tier()
                .replace("<x>", &roman(level + 1))
                .to_uppercase();
            let tier_w = canvas.measure(S, &tier_text, r(1.3), DOM_BOLD).max(r(5.0)) + r(1.0);
            let pill = Rect::new(x0, y0 + (r(2.0) - r(1.7)) / 2.0, tier_w, r(1.7));
            let pill_color = TIER_COLORS.get(level as usize).copied().unwrap_or(GREEN);
            canvas.rounded_rect(S, pill, r(0.6), pill_color);
            text_line(
                canvas,
                &tier_text,
                pill.x + pill.w / 2.0,
                pill.y,
                r(1.7),
                r(1.3),
                DOM_BOLD,
                Rgba::WHITE,
                Align::Center,
            );
            text_line(
                canvas,
                &strings::upgrade_name(row.id),
                pill.x + pill.w + r(0.9),
                pill.y,
                r(1.7),
                r(1.3),
                false,
                if dark { Rgba::WHITE } else { BODY_TEXT },
                Align::Left,
            );

            let tiers = &upgrades()[row.id.index()];
            let Some(requirements) = &row.requirements else {
                let text = strings::shop_maximum_level()
                    .replace("<currentMult>", &format_big_number(current));
                text_line(
                    canvas,
                    &text,
                    x0 + r(48.0),
                    y0,
                    r(1.7),
                    r(1.3),
                    false,
                    GREEN,
                    Align::Right,
                );
                continue;
            };
            let tier = &tiers[level as usize];
            let description = strings::upgrade_description(row.id)
                .replace("<currentMult>", &js_to_fixed(current, 2))
                .replace("<newMult>", &js_to_fixed(current + tier.improvement, 2));
            text_line(
                canvas,
                &description,
                x0 + r(48.0),
                y0,
                r(1.7),
                r(1.3),
                false,
                Rgba::hex(0xaaaaaa),
                Align::Right,
            );

            for (k, req) in requirements.iter().enumerate() {
                let rect = req.rect;
                if let Ok(shape) = Shape::parse(req.shape_key) {
                    canvas.shape(
                        S,
                        &shape,
                        rect.x + rect.w / 2.0,
                        rect.y + r(2.0),
                        r(4.0),
                        1.0,
                    );
                }
                // Pin button.
                let pinned = Self::is_shape_pinned(world, extras, req.shape_key);
                // `opacity 0.12s`, 0.6 to 0.7; `.pressed` scale(0.98) at
                // once, over the pop animation (`!important`).
                let pa = self.fx(
                    Target::ShopPin(row.id, k),
                    hover(&req.pin),
                    Timing::STYLED,
                    now,
                );
                let (icon, size, mut alpha) = if req.shape_key == goal_key {
                    ("ui/current_goal_marker", 0.95, 0.6)
                } else if pinned {
                    ("ui/unpin_shape", 0.75, pa.hover_mix(0.6, 0.7))
                } else {
                    ("ui/pin", 0.95, pa.hover_mix(0.6, 0.7))
                };
                // `.pinned` and `.unpinned` play a 0.3 s pop when set: for a
                // shape pinned when the rows rendered, and on each click.
                let clicked = self
                    .pin_clicked
                    .iter()
                    .find(|c| (c.0, c.1) == (row.id, k))
                    .map(|c| c.2);
                let popped_at = if req.shape_key == goal_key {
                    None
                } else {
                    clicked.or(pinned.then_some(rendered_at))
                };
                let mut scale = 1.0;
                if let Some(at) = popped_at {
                    let t = ((now - at) / 0.3) as f32;
                    if t < 1.0 {
                        scale = keyframes(&[(0.0, 0.8), (0.3, 1.2), (1.0, 1.0)], t);
                        alpha = keyframes(&[(0.0, 1.0), (0.3, 1.0), (1.0, alpha)], t);
                    }
                }
                if req.shape_key != goal_key {
                    scale += (0.98 - scale) * pa.press;
                }
                let (px, py) = req.pin.center();
                let pin_start = canvas.list.len();
                canvas.named_centered(S, icon, px, py, req.pin.w * size * scale, alpha);
                if dark {
                    canvas.list.invert_from(pin_start);
                }
                // `button.showInfo`: 95%, 0.5 (0.6 hovered), inverted dark.
                let (ix, iy) = req.info.center();
                let ia = self.fx(
                    Target::ShopInfo(row.id, k),
                    hover(&req.info),
                    Timing::STYLED,
                    now,
                );
                let info_alpha = ia.hover_mix(0.5, 0.6);
                let info_start = canvas.list.len();
                canvas.named_centered(S, "ui/info_button", ix, iy, req.info.w * 0.95, info_alpha);
                if dark {
                    canvas.list.invert_from(info_start);
                }
                scale_drawn(canvas, info_start, req.info, ia.scale(0.98));

                // Amount with its progress bar.
                let have = goals.stored_shapes.get(req.shape_key) as f64;
                let progress = (have / req.amount).min(1.0) as f32;
                let amount = Rect::new(rect.x, rect.y + r(4.4), rect.w, r(1.6));
                let amount_bg = if dark {
                    Rgba::hex(0x333438)
                } else {
                    Rgba::hex(0xe2e4e6)
                };
                canvas.rounded_rect(S, amount, r(0.6), amount_bg);
                if progress > 0.0 {
                    let bar = Rect::new(amount.x, amount.y, amount.w * progress, amount.h);
                    let color = if progress >= 1.0 {
                        GREEN
                    } else if dark {
                        Rgba::hex(0x8c8d96)
                    } else {
                        Rgba::hex(0xbdbfca)
                    };
                    canvas.rounded_rect(S, bar, r(0.6), color);
                }
                let label = format!(
                    "{} / {}",
                    format_big_number(have),
                    format_big_number(req.amount)
                );
                text_line(
                    canvas,
                    &label,
                    amount.x + amount.w / 2.0,
                    amount.y + r(0.1),
                    r(1.3),
                    r(1.0),
                    false,
                    if dark { Rgba::WHITE } else { BODY_TEXT },
                    Align::Center,
                );
            }

            // Buy button.
            let buyable = goals.can_unlock_upgrade(row.id);
            // `opacity 0.2s`: 1, 0.9 under the mouse; `.pressed`
            // scale(0.98) at once, over the pulse (`!important`).
            let ba = self.fx(
                Target::ShopBuy(row.id),
                buyable && hover(&row.buy),
                Timing::SLOW_HOVER,
                now,
            );
            let mut rect = row.buy;
            let (bg, mut opacity) = if buyable {
                // Pulses to a 10% lighter green and 102% size at 50% of 1s.
                // The animation starts with the row's element.
                let phase = ((now - rendered_at) % 1.0) as f32;
                let k = keyframes(&[(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)], phase);
                let s = 1.0 + 0.02 * k;
                let s = s + (0.98 - s) * ba.press;
                let (cx, cy) = rect.center();
                rect = Rect::new(
                    cx - rect.w * s / 2.0,
                    cy - rect.h * s / 2.0,
                    rect.w * s,
                    rect.h * s,
                );
                let light = Rgba::from_rgba(0x8b, 0xcc, 0x8e, 1.0);
                let mix = |a: f32, b: f32| a + (b - a) * k;
                (
                    Rgba([
                        mix(GREEN.0[0], light.0[0]),
                        mix(GREEN.0[1], light.0[1]),
                        mix(GREEN.0[2], light.0[2]),
                        1.0,
                    ]),
                    1.0,
                )
            } else {
                (Rgba::hex(0xaaaaaa), 0.3)
            };
            if buyable {
                opacity *= ba.hover_mix(1.0, 0.9);
            }
            Self::styled_button(
                canvas,
                ui,
                rect,
                &strings::shop_button_unlock(),
                bg,
                opacity,
            );
        }
        canvas.list.fade_from(inner_start, inner_fade * element);
    }

    fn draw_unlock(
        &self,
        canvas: &mut Canvas,
        ui: &Ui,
        screen: &UnlockScreen,
        hover: &dyn Fn(&Rect) -> bool,
        now: f64,
    ) {
        let r = |v: f32| ui.r(v);
        // The entrance: the screen fades in over 0.1 s, the dialog over
        // 0.5 s, while the title and subtitle drop in from above and the
        // contents swing in from the left, overshooting twice.
        let t = (now - screen.shown_at) as f32;
        let vh = ui.h / 100.0;
        let vw = ui.w / 100.0;
        let all_start = canvas.list.len();
        // `background: rgba(#333538, 0.98) dialog_bg_pattern.png top left /
        // 1rem repeat`: the pattern over the color.
        Self::draw_dialog_pattern(canvas, ui, Rgba::from_rgba(0x33, 0x35, 0x38, 0.98));
        let layout = Self::unlock_layout(ui, canvas, screen);
        let dialog_start = canvas.list.len();
        let cx = ui.w / 2.0;
        let title = strings::level_title()
            .replace("<level>", &format!("{:02}", screen.level))
            .to_uppercase();
        let title_start = canvas.list.len();
        text_line(
            canvas,
            &title,
            cx,
            layout.title_top,
            r(2.4),
            r(4.0),
            false,
            Rgba::WHITE,
            Align::Center,
        );
        let drop = keyframes(
            &[(0.0, -50.0), (0.5, 5.0), (0.75, -2.0), (1.0, 0.0)],
            t / 0.5,
        );
        canvas.list.translate_from(title_start, 0.0, drop * vh);
        let subtitle_start = canvas.list.len();
        text_line(
            canvas,
            &strings::level_completed().to_uppercase(),
            cx,
            layout.subtitle_top,
            r(1.7),
            r(1.3),
            false,
            GREEN,
            Align::Center,
        );
        let drop = keyframes(
            &[(0.0, -60.0), (0.5, 6.0), (0.75, -3.0), (1.0, 0.0)],
            t / 0.5,
        );
        canvas.list.translate_from(subtitle_start, 0.0, drop * vh);
        let contents_start = canvas.list.len();
        let left = cx - r(20.0);
        // `.rewardDesc`: #aaacaf, its `<strong>` white.
        for (i, line) in layout.desc_lines.iter().enumerate() {
            for frag in line {
                let color = if frag.bold {
                    Rgba::WHITE
                } else {
                    Rgba::hex(0xaaacaf)
                };
                text_line(
                    canvas,
                    &frag.text,
                    left + frag.x,
                    layout.desc_top + i as f32 * r(1.7),
                    r(1.7),
                    r(1.3),
                    false,
                    color,
                    Align::Left,
                );
            }
        }
        let px = (r(20.0) * canvas.dpr).round() as u32;
        for (rect, name) in layout.images.iter().zip(reward_pictures(screen.reward)) {
            // `border-radius: 0.6rem`, `box-shadow: 0.2rem 0.3rem 0 0
            // rgba(0, 0, 0, 0.15)`.
            let shadow = Rect::new(rect.x + r(0.2), rect.y + r(0.3), rect.w, rect.h);
            canvas.rounded_rect(S, shadow, r(0.6), Rgba::from_rgba(0, 0, 0, 0.15));
            if let Some(region) = canvas.assets.ui_image_rounded(
                &format!("building_tutorials/{name}.png"),
                px,
                px,
                r(0.6) * canvas.dpr,
            ) {
                canvas.sprite(S, &region, *rect, Rgba::WHITE);
            }
        }
        let swing = keyframes(
            &[(0.0, -100.0), (0.5, 5.0), (0.75, -2.0), (1.0, 0.0)],
            t / 0.5,
        );
        canvas.list.translate_from(contents_start, swing * vw, 0.0);
        let ready = Self::unlock_button_ready(screen, now);
        // A `.styledButton`: 0.9 under the mouse over 0.12s, the default
        // `.pressed` scale(0.98) at once.
        let a = self.fx(
            Target::NextLevel,
            ready && hover(&layout.button),
            crate::press::Timing::STYLED,
            now,
        );
        let opacity = if !ready { 0.8 } else { a.hover_mix(1.0, 0.9) };
        let button_start = canvas.list.len();
        Self::styled_button(
            canvas,
            ui,
            layout.button,
            &strings::level_button_next(),
            BLUE,
            opacity,
        );
        if !ready {
            // The ::after wipe: covers from `left` (0 -> 100%) to the right.
            let t = ((now - screen.shown_at) / screen.delay) as f32;
            let b = layout.button;
            let x = b.x + b.w * t.clamp(0.0, 1.0);
            canvas.fill(
                S,
                Rect::new(x, b.y, b.x + b.w - x, b.h),
                Rgba::from_rgba(0, 10, 20, 0.8 * 0.8),
            );
        }
        crate::press::scale_drawn(canvas, button_start, layout.button, a.scale(0.98));
        canvas.list.fade_from(dialog_start, ease(t / 0.5));
        canvas.list.fade_from(all_start, ease(t / 0.1));
    }

    fn draw_notifications(&self, canvas: &mut Canvas, ui: &Ui, now: f64) {
        let r = |v: f32| ui.r(v);
        let width = r(15.0);
        let total_w = width + r(3.5) + r(1.0);
        let x = ui.w - r(1.0) - total_w;
        let laid: Vec<(Vec<String>, f32)> = self
            .notifications
            .iter()
            .map(|n| {
                let lines = wrap(canvas, &n.text, r(1.0), false, width);
                let h = r(1.4) + lines.len() as f32 * r(1.3);
                (lines, h)
            })
            .collect();
        let mut bottom = ui.h - r(6.0);
        for (n, (lines, h)) in self.notifications.iter().zip(laid).rev() {
            let top = bottom - h;
            bottom = top - r(0.3);
            let t = ((now - n.shown_at) / NOTIFICATION_SECONDS) as f32;
            let opacity = keyframes(&[(0.0, 1.0), (0.87, 1.0), (0.95, 0.5), (1.0, 0.0)], t);
            let scale = keyframes(&[(0.0, 1.0), (0.87, 1.0), (0.95, 1.05), (1.0, 0.5)], t);
            // transform-origin: right center.
            let right = x + total_w;
            let cy = top + h / 2.0;
            let rect = Rect::new(
                right - total_w * scale,
                cy - h * scale / 2.0,
                total_w * scale,
                h * scale,
            );
            canvas.rounded_rect(
                S,
                rect,
                r(0.6) * scale,
                if self.dark {
                    Rgba::from_rgba(0x55, 0x59, 0x5d, 0.8 * opacity)
                } else {
                    Rgba::from_rgba(0x33, 0x34, 0x38, 0.8 * opacity)
                },
            );
            let icon = r(1.5) * scale;
            canvas.named_centered(
                S,
                n.kind.icon(),
                rect.x + r(0.8) * scale + icon / 2.0,
                cy,
                icon,
                opacity,
            );
            for (i, line) in lines.iter().enumerate() {
                text_line(
                    canvas,
                    line,
                    rect.x + r(3.5) * scale,
                    rect.y + (r(0.7) + i as f32 * r(1.3)) * scale,
                    r(1.3) * scale,
                    r(1.0) * scale,
                    false,
                    Rgba::WHITE.with_alpha(opacity),
                    Align::Left,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rich_text_breaks_at_br_and_marks_strong() {
        let mut assets = shapez_render::assets::Assets::load_default().expect("assets");
        let mut list = shapez_render::draw::DrawList::default();
        let camera = shapez_render::camera::Camera::new([1280.0, 720.0]);
        let canvas = Canvas::new(&mut list, &mut assets, camera, 1.0);
        let lines = layout_rich_text(&canvas, "a <strong>b</strong><br><br>c", 14.0, 500.0);
        assert_eq!(lines.len(), 3);
        assert!(lines[1].is_empty());
        let first: Vec<(&str, bool)> = lines[0].iter().map(|f| (f.text.as_str(), f.bold)).collect();
        assert!(first.contains(&("b", true)));
        assert!(first.iter().any(|&(t, b)| t.starts_with('a') && !b));
        assert_eq!(lines[2][0].text, "c");
        // A trailing `<br>` adds no line; a second one adds an empty one.
        assert_eq!(layout_rich_text(&canvas, "a<br>", 14.0, 500.0).len(), 1);
        assert_eq!(layout_rich_text(&canvas, "a<br><br>", 14.0, 500.0).len(), 2);
        assert_eq!(lines[2][0].x, 0.0);
    }

    #[test]
    fn hints_off_shows_the_shop_from_the_start() {
        // hud.js: shop and statistics are hidden before level 3 only while
        // offerHints is on.
        let mut world = World::new_game(1, 60.0, Default::default());
        let mut hud = Hud::new(&world);
        assert!(!hud.shop_button_visible(&world));
        hud.offer_hints = false;
        assert!(hud.shop_button_visible(&world));
        hud.offer_hints = true;
        world.hub_goals.level = 3;
        assert!(hud.shop_button_visible(&world));
    }

    #[test]
    fn toolbar_follows_the_modes_exclusions() {
        use shapez_sim::puzzle::GameMode;
        let regular = GameMode::regular();
        let edit = GameMode::puzzle_edit();
        let play = GameMode::puzzle_play(&[MetaBuilding::Cutter]);
        let r = primary(&regular, Layer::Regular);
        assert!(!r.contains(&MetaBuilding::GoalAcceptor));
        assert_eq!(r[0], MetaBuilding::Belt);
        let e = primary(&edit, Layer::Regular);
        assert_eq!(
            e[..3],
            [
                MetaBuilding::ConstantProducer,
                MetaBuilding::GoalAcceptor,
                MetaBuilding::Belt
            ]
        );
        let p = toolbar_buildings(&play, Layer::Regular);
        assert!(!p.contains(&MetaBuilding::Cutter));
        assert!(!p.contains(&MetaBuilding::ConstantProducer));
        assert!(in_required_buildings(MetaBuilding::Block));
        assert!(!in_required_buildings(MetaBuilding::Belt));
        // A building's key works only where the toolbar shows it.
        let key = bindings::building_key("constant_producer").expect("bound");
        assert_eq!(
            building_for_key(&edit, Layer::Regular, key),
            Some(MetaBuilding::ConstantProducer)
        );
        assert_eq!(building_for_key(&play, Layer::Regular, key), None);
    }

    #[test]
    fn rem_matches_upstream() {
        assert_eq!(rem_for([1280.0, 720.0]), 13.68);
        assert_eq!(rem_for([1920.0, 1080.0]), 20.52);
    }

    #[test]
    fn keybinding_hints_follow_upstreams_conditions() {
        let world = World::new_game(1, 60.0, Default::default());
        let labels = |placing: Placing, overview: bool| -> Vec<String> {
            keybinding_rows(&world, placing, overview)
                .into_iter()
                .map(|(_, l)| l)
                .collect()
        };
        // Seen in upstream's fresh game.
        assert_eq!(
            labels(Placing::default(), false),
            ["Move", "Delete", "Pipette", "Select area"]
        );
        let belt = Placing {
            current: Some(MetaBuilding::Belt),
            ..Placing::default()
        };
        assert_eq!(
            labels(belt, false),
            [
                "Move",
                "Stop placement",
                "Pipette",
                "Place building",
                "Rotate building",
                "Enable belt planner"
            ]
        );
        let planning = Placing {
            belt_planner: true,
            ..belt
        };
        assert_eq!(
            labels(planning, false),
            [
                "Move",
                "Stop placement",
                "Pipette",
                "Place building",
                "Flip planner side"
            ]
        );
        let miner = Placing {
            current: Some(MetaBuilding::Miner),
            ..Placing::default()
        };
        assert!(labels(miner, false).contains(&"Place multiple".to_string()));
        assert_eq!(
            labels(Placing::default(), true),
            ["Move", "Create marker", "Select area"]
        );
    }

    #[test]
    fn roman_numbers() {
        assert_eq!(roman(1), "I");
        assert_eq!(roman(4), "IV");
        assert_eq!(roman(9), "IX");
        assert_eq!(roman(14), "XIV");
        assert_eq!(roman(49), "XLIX");
        assert_eq!(roman(50), "50");
    }

    #[test]
    fn cycling_skips_locked_and_selected_buildings() {
        let world = World::new_game(1, 60.0, Default::default());
        let mut hud = Hud::new(&world);
        // Level 1: belt and miner are the only unlocked primary buildings.
        let first = hud.cycle_buildings(&world, None, false, false);
        assert_eq!(first, Some(HudAction::Select(Some(MetaBuilding::Miner))));
        hud.on_selection_changed(&world.mode, Some(MetaBuilding::Miner));
        let next = hud.cycle_buildings(&world, Some(MetaBuilding::Miner), false, false);
        assert_eq!(next, Some(HudAction::Select(Some(MetaBuilding::Belt))));
        // Locked buildings can't be selected.
        assert_eq!(
            hud.select_building(&world, MetaBuilding::Cutter, None, false),
            None
        );
        // Selecting the selected building deselects it.
        assert_eq!(
            hud.select_building(&world, MetaBuilding::Belt, Some(MetaBuilding::Belt), false),
            Some(HudAction::Select(None))
        );
    }

    #[test]
    fn finishing_a_level_shows_the_unlock_screen() {
        let mut world = World::new_game(1, 60.0, Default::default());
        let mut hud = Hud::new(&world);
        world.hub_goals.on_goal_completed(1);
        hud.update(&world, 10.0);
        let screen = hud.unlock.as_ref().expect("unlock screen");
        assert_eq!(screen.level, 1);
        assert_eq!(screen.reward, Reward::CutterAndTrash);
        assert!(hud.blocking_overlay_open());
    }

    /// Draws the HUD's level-complete screen `t` seconds after it shows.
    fn unlock_frame(hud: &Hud, t: f64) -> Vec<shapez_render::draw::Instance> {
        let mut assets = shapez_render::assets::Assets::load_default().expect("assets");
        let mut list = shapez_render::draw::DrawList::default();
        let camera = shapez_render::camera::Camera::new([1280.0, 720.0]);
        let mut canvas = Canvas::new(&mut list, &mut assets, camera, 1.0);
        let ui = Ui::new(canvas.camera.viewport);
        let screen = hud.unlock.as_ref().unwrap();
        hud.draw_unlock(&mut canvas, &ui, screen, &|_| false, screen.shown_at + t);
        list.instances
    }

    #[test]
    fn the_level_screen_drops_and_swings_in() {
        let mut world = World::new_game(1, 60.0, Default::default());
        let mut hud = Hud::new(&world);
        world.hub_goals.on_goal_completed(1);
        hud.update(&world, 10.0);
        let done = unlock_frame(&hud, 1.0);
        let start = unlock_frame(&hud, 0.0);
        let half = unlock_frame(&hud, 0.25);
        assert_eq!(done.len(), half.len());
        // At 0 s nothing shows; at 0.25 s the screen is in and the dialog
        // half faded.
        assert!(start.iter().all(|i| i.color[3] == 0.0));
        assert!((half[0].color[3] - done[0].color[3]).abs() < 1e-4);
        // Halfway through the 0.5 s, the moving parts sit at their first
        // overshoot: the title 5vh, the subtitle 6vh down, the contents
        // 5vw right (the button's wipe shrinks, so skip what changed size).
        let mut moves: Vec<(i32, i32)> = half
            .iter()
            .zip(&done)
            .filter(|(a, b)| a.half_size == b.half_size)
            .map(|(a, b)| {
                (
                    ((a.center[0] - b.center[0]) * 10.0).round() as i32,
                    ((a.center[1] - b.center[1]) * 10.0).round() as i32,
                )
            })
            .collect();
        moves.sort();
        moves.dedup();
        assert_eq!(moves, [(0, 0), (0, 360), (0, 432), (640, 0)]);
        let faded = half
            .iter()
            .zip(&done)
            .filter(|(a, b)| a.color[3] > 0.0 && (a.color[3] / b.color[3] - 0.5).abs() < 1e-3)
            .count();
        assert!(faded > 10);
    }

    #[test]
    fn the_shop_fades_in_and_its_pinned_buttons_pop() {
        let world = World::new_game(1, 60.0, Default::default());
        let mut extras = SaveExtras::default();
        let mut hud = Hud::new(&world);
        let goal = world.hub_goals.current_goal.definition.to_short_key();
        let shape = upgrades()
            .iter()
            .map(|tiers| tiers[0].required[0].shape)
            .find(|s| *s != goal)
            .unwrap();
        Hud::pin_shape(&world, &mut extras, shape);
        hud.open_shop();
        let frame = |hud: &Hud, now: f64| {
            let mut assets = shapez_render::assets::Assets::load_default().expect("assets");
            let mut list = shapez_render::draw::DrawList::default();
            let camera = shapez_render::camera::Camera::new([1280.0, 720.0]);
            let mut canvas = Canvas::new(&mut list, &mut assets, camera, 1.0);
            let ui = Ui::new(canvas.camera.viewport);
            hud.draw_shop(&mut canvas, &ui, &world, &extras, &|_| false, now);
            list.instances
        };
        let first = frame(&hud, 100.0);
        let later = frame(&hud, 101.0);
        // The first frame: the background is transparent and the dialog
        // invisible; a second on, both are in.
        assert_eq!(first[0].color[3], 0.0);
        assert!(first[1..].iter().all(|i| i.color[3] == 0.0));
        assert!(
            (later[0].color[3] - MODAL_BG.0[3]).abs() < 1e-4,
            "{:?}",
            &later[..2]
        );
        // 0.09 s in (30% of the pop), the pinned button is at 120%.
        let pop = frame(&hud, 100.09);
        let grown = pop
            .iter()
            .zip(&later)
            .filter(|(a, b)| (a.half_size[0] / b.half_size[0] - 1.2).abs() < 1e-3)
            .count();
        assert!(grown >= 1, "the pinned button pops");
        // Closing and opening again restarts the entrance.
        hud.close_shop();
        hud.open_shop();
        assert_eq!(frame(&hud, 200.0)[0].color[3], 0.0);
    }

    #[test]
    fn the_toolbars_slide_in_and_swap_with_the_layer() {
        let mut world = World::new_game(1, 60.0, Default::default());
        let mut hud = Hud::new(&world);
        hud.vignette = false;
        let hud = hud;
        let extras = SaveExtras::default();
        // The bottom of the toolbar row's background.
        let toolbar_bottom = |hud: &Hud, world: &World, now: f64| {
            let mut assets = shapez_render::assets::Assets::load_default().expect("assets");
            let mut list = shapez_render::draw::DrawList::default();
            let camera = shapez_render::camera::Camera::new([1280.0, 720.0]);
            let mut canvas = Canvas::new(&mut list, &mut assets, camera, 1.0);
            hud.draw(
                &mut canvas,
                world,
                &extras,
                Placing::default(),
                None,
                false,
                now,
            );
            list.instances
                .iter()
                .filter(|i| (i.center[0] - 640.0).abs() < 1.0 && i.half_size[0] > 100.0)
                .map(|i| i.center[1] + i.half_size[1])
                .fold(f32::MIN, f32::max)
        };
        // The first frame has it 10rem down (out of sight); halfway
        // through the 0.12 s it is 5rem down, then in place.
        assert_eq!(toolbar_bottom(&hud, &world, 10.0), f32::MIN);
        let half = toolbar_bottom(&hud, &world, 10.06);
        let placed = toolbar_bottom(&hud, &world, 10.2);
        assert!(placed > 680.0 && placed <= 710.0, "{placed}");
        let rem = Ui::new([1280.0, 720.0]).r(1.0);
        assert!((half - placed - 5.0 * rem).abs() < 0.01, "{half}");
        // To the wires layer: the regular toolbar slides away as the wires
        // one comes up; halfway, both are drawn.
        world.current_layer = Layer::Wires;
        let mut assets = shapez_render::assets::Assets::load_default().expect("assets");
        let mut list = shapez_render::draw::DrawList::default();
        let camera = shapez_render::camera::Camera::new([1280.0, 720.0]);
        let mut canvas = Canvas::new(&mut list, &mut assets, camera, 1.0);
        hud.draw(
            &mut canvas,
            &world,
            &extras,
            Placing::default(),
            None,
            false,
            20.0,
        );
        let slides = hud.toolbar_slides.clone().map(|s| s.get());
        assert!((slides[0].offset(20.06) - 0.5).abs() < 1e-3);
        assert!((slides[1].offset(20.06) - 0.5).abs() < 1e-3);
        assert_eq!(slides[0].offset(20.2), 1.0);
        assert_eq!(slides[1].offset(20.2), 0.0);
    }
}

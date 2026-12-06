//! Keys and mouse buttons, independent of the windowing library, so the
//! game can be driven by a window or by a test script alike.
//!
//! The bindings are upstream's (`KEYMAPPINGS` in `key_action_mapper.js`)
//! with the player's overrides.

/// A key the game reacts to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    /// A letter or digit, uppercase (`keyToKeyCode`).
    Char(char),
    Shift,
    Ctrl,
    Alt,
    Escape,
    Enter,
    Space,
    Tab,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    Plus,
    Minus,
    Delete,
    F2,
    /// Any other key, by its `keyCode`.
    Code(u16),
}

impl Key {
    /// A letter or digit key.
    pub fn ch(c: char) -> Key {
        Key::Char(c.to_ascii_uppercase())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
}

/// The bindings in use: upstream's defaults (`KEYMAPPINGS`) with the
/// player's overrides (`keybindingOverrides`) applied; see [`keymap`].
pub mod bindings {
    use super::Key;
    use super::keymap::key;

    macro_rules! binding {
        ($($name:ident => $id:literal),* $(,)?) => {
            $(
                #[doc = concat!("`", $id, "`.")]
                pub fn $name() -> Key {
                    key($id)
                }
            )*
        };
    }

    binding! {
        // navigation
        map_move_up => "mapMoveUp",
        map_move_right => "mapMoveRight",
        map_move_down => "mapMoveDown",
        map_move_left => "mapMoveLeft",
        map_move_faster => "mapMoveFaster",
        center_map => "centerMap",
        map_zoom_in => "mapZoomIn",
        map_zoom_out => "mapZoomOut",
        create_marker => "createMarker",
        // ingame
        menu_open_shop => "menuOpenShop",
        menu_open_stats => "menuOpenStats",
        menu_close => "menuClose",
        toggle_hud => "toggleHud",
        export_screenshot => "exportScreenshot",
        toggle_fps_info => "toggleFPSInfo",
        show_shape_tooltip => "showShapeTooltip",
        switch_layers => "switchLayers",
        // placement
        pipette => "pipette",
        rotate_to_up => "rotateToUp",
        rotate_to_down => "rotateToDown",
        rotate_to_right => "rotateToRight",
        rotate_to_left => "rotateToLeft",
        rotate_while_placing => "rotateWhilePlacing",
        rotate_inverse_modifier => "rotateInverseModifier",
        cycle_building_variants => "cycleBuildingVariants",
        cycle_buildings => "cycleBuildings",
        switch_direction_lock_side => "switchDirectionLockSide",
        copy_wire_value => "copyWireValue",
        // placementModifiers
        lock_belt_direction => "lockBeltDirection",
        placement_disable_auto_orientation => "placementDisableAutoOrientation",
        place_multiple => "placeMultiple",
        place_inverse => "placeInverse",
        // massSelect
        mass_select_start => "massSelectStart",
        mass_select_select_multiple => "massSelectSelectMultiple",
        mass_select_copy => "massSelectCopy",
        mass_select_cut => "massSelectCut",
        mass_select_clear => "massSelectClear",
        paste_last_blueprint => "pasteLastBlueprint",
        confirm_mass_delete => "confirmMassDelete",
        // general
        back => "back",
        confirm => "confirm",
    }

    /// `KEYMAPPINGS.buildings`: the toolbar's keys, by building id.
    pub fn building_key(id: &str) -> Option<Key> {
        super::keymap::find(id)
            .filter(|m| m.category == "buildings")
            .map(|_| key(id))
    }
}

/// `KEYMAPPINGS` (`key_action_mapper.js`) and the player's overrides.
pub mod keymap {
    use std::cell::RefCell;

    use super::Key;

    /// One keybinding.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Mapping {
        pub id: &'static str,
        pub category: &'static str,
        /// The default `keyCode`.
        pub code: u16,
        /// Can't be changed (`builtin`).
        pub builtin: bool,
    }

    const fn m(category: &'static str, id: &'static str, code: u16) -> Mapping {
        Mapping {
            id,
            category,
            code,
            builtin: false,
        }
    }

    const fn c(ch: char) -> u16 {
        ch as u16
    }

    /// Every keybinding, in upstream's order (`mods` is empty).
    pub const KEYMAPPINGS: &[Mapping] = &[
        m("general", "confirm", 13),
        Mapping {
            builtin: true,
            ..m("general", "back", 27)
        },
        m("ingame", "menuOpenShop", c('F')),
        m("ingame", "menuOpenStats", c('G')),
        m("ingame", "menuClose", c('Q')),
        m("ingame", "toggleHud", 113),
        m("ingame", "exportScreenshot", 114),
        m("ingame", "toggleFPSInfo", 115),
        m("ingame", "switchLayers", c('E')),
        m("ingame", "showShapeTooltip", 18),
        m("navigation", "mapMoveUp", c('W')),
        m("navigation", "mapMoveRight", c('D')),
        m("navigation", "mapMoveDown", c('S')),
        m("navigation", "mapMoveLeft", c('A')),
        m("navigation", "mapMoveFaster", 16),
        m("navigation", "centerMap", 32),
        m("navigation", "mapZoomIn", 187),
        m("navigation", "mapZoomOut", 189),
        m("navigation", "createMarker", c('M')),
        m("buildings", "constant_producer", c('H')),
        m("buildings", "goal_acceptor", c('N')),
        m("buildings", "block", c('4')),
        m("buildings", "belt", c('1')),
        m("buildings", "balancer", c('2')),
        m("buildings", "underground_belt", c('3')),
        m("buildings", "miner", c('4')),
        m("buildings", "cutter", c('5')),
        m("buildings", "rotator", c('6')),
        m("buildings", "stacker", c('7')),
        m("buildings", "mixer", c('8')),
        m("buildings", "painter", c('9')),
        m("buildings", "trash", c('0')),
        m("buildings", "item_producer", c('L')),
        m("buildings", "storage", c('Y')),
        m("buildings", "reader", c('U')),
        m("buildings", "lever", c('I')),
        m("buildings", "filter", c('O')),
        m("buildings", "display", c('P')),
        m("buildings", "wire", c('1')),
        m("buildings", "wire_tunnel", c('2')),
        m("buildings", "constant_signal", c('3')),
        m("buildings", "logic_gate", c('4')),
        m("buildings", "virtual_processor", c('5')),
        m("buildings", "analyzer", c('6')),
        m("buildings", "comparator", c('7')),
        m("buildings", "transistor", c('8')),
        m("placement", "pipette", c('Q')),
        m("placement", "rotateWhilePlacing", c('R')),
        m("placement", "rotateInverseModifier", 16),
        m("placement", "rotateToUp", 38),
        m("placement", "rotateToDown", 40),
        m("placement", "rotateToRight", 39),
        m("placement", "rotateToLeft", 37),
        m("placement", "cycleBuildingVariants", c('T')),
        m("placement", "cycleBuildings", 9),
        m("placement", "switchDirectionLockSide", c('R')),
        m("placement", "copyWireValue", c('Z')),
        m("massSelect", "massSelectStart", 17),
        m("massSelect", "massSelectSelectMultiple", 16),
        m("massSelect", "massSelectCopy", c('C')),
        m("massSelect", "massSelectCut", c('X')),
        m("massSelect", "massSelectClear", c('B')),
        m("massSelect", "confirmMassDelete", 46),
        m("massSelect", "pasteLastBlueprint", c('V')),
        m("placementModifiers", "lockBeltDirection", 16),
        m("placementModifiers", "placementDisableAutoOrientation", 17),
        m("placementModifiers", "placeMultiple", 16),
        m("placementModifiers", "placeInverse", 18),
    ];

    /// The categories with keybindings, in order.
    pub const CATEGORIES: [&str; 7] = [
        "general",
        "ingame",
        "navigation",
        "buildings",
        "placement",
        "massSelect",
        "placementModifiers",
    ];

    // Per thread: the app reads keys on its main thread only, and tests run
    // one shell per thread.
    thread_local! {
        static OVERRIDES: RefCell<Vec<(String, u16)>> = const { RefCell::new(Vec::new()) };
    }

    pub fn find(id: &str) -> Option<&'static Mapping> {
        KEYMAPPINGS.iter().find(|m| m.id == id)
    }

    /// `keybindingOverrides` as `app_settings.bin` keeps them.
    pub fn set_overrides(overrides: &[(String, f64)]) {
        let list = overrides
            .iter()
            .filter(|(_, code)| *code >= 1.0 && *code < 65536.0)
            .map(|(id, code)| (id.clone(), *code as u16))
            .collect();
        OVERRIDES.with(|o| *o.borrow_mut() = list);
    }

    /// The overriding key code, if any (`getKeybindingOverrides()[id]`).
    pub fn override_of(id: &str) -> Option<u16> {
        OVERRIDES.with(|o| o.borrow().iter().find(|(k, _)| k == id).map(|(_, c)| *c))
    }

    /// The key code in use for `id` (`Keybinding.keyCode` once
    /// `KeyActionMapper` applied the overrides).
    pub fn code(id: &str) -> u16 {
        OVERRIDES.with(|o| resolve(&o.borrow(), id))
    }

    fn resolve(overrides: &[(String, u16)], id: &str) -> u16 {
        let over = || overrides.iter().find(|(k, _)| k == id).map(|(_, c)| *c);
        match find(id) {
            Some(m) if !m.builtin => over().unwrap_or(m.code),
            Some(m) => m.code,
            None => 0,
        }
    }

    /// The key in use for `id`.
    pub fn key(id: &str) -> Key {
        Key::from_code(code(id))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn overrides_change_the_key_but_not_a_builtin() {
            let o = vec![("menuOpenShop".to_string(), 72), ("back".to_string(), 81)];
            assert_eq!(resolve(&[], "menuOpenShop"), 70);
            assert_eq!(resolve(&o, "menuOpenShop"), 72);
            assert_eq!(resolve(&o, "back"), 27);
            assert_eq!(resolve(&o, "nothing"), 0);
        }
    }
}

impl Key {
    /// The key's `keyCode`.
    pub fn code(self) -> u16 {
        match self {
            Key::Char(c) => c as u16,
            Key::Shift => 16,
            Key::Ctrl => 17,
            Key::Alt => 18,
            Key::Escape => 27,
            Key::Enter => 13,
            Key::Space => 32,
            Key::Tab => 9,
            Key::ArrowUp => 38,
            Key::ArrowDown => 40,
            Key::ArrowLeft => 37,
            Key::ArrowRight => 39,
            Key::Plus => 187,
            Key::Minus => 189,
            Key::Delete => 46,
            Key::F2 => 113,
            Key::Code(c) => c,
        }
    }

    /// The key with `keyCode` `code` (the named variants where there is
    /// one, so keys compare equal however they were made).
    pub fn from_code(code: u16) -> Key {
        match code {
            48..=57 | 65..=90 => Key::Char(code as u8 as char),
            16 => Key::Shift,
            17 => Key::Ctrl,
            18 => Key::Alt,
            27 => Key::Escape,
            13 => Key::Enter,
            32 => Key::Space,
            9 => Key::Tab,
            38 => Key::ArrowUp,
            40 => Key::ArrowDown,
            37 => Key::ArrowLeft,
            39 => Key::ArrowRight,
            187 => Key::Plus,
            189 => Key::Minus,
            46 => Key::Delete,
            113 => Key::F2,
            c => Key::Code(c),
        }
    }

    /// `getStringForKeyCode`: how the key is written on keycaps in the UI.
    pub fn label(self) -> String {
        label_of_code(self.code())
    }
}

/// `getStringForKeyCode(code)`.
pub fn label_of_code(code: u16) -> String {
    use shapez_render::translations::t;
    let s = match code {
        1 => "LMB",
        2 => "MMB",
        3 => "RMB",
        4 => "MB4",
        5 => "MB5",
        8 => "⌫",
        9 => return t("global.keys.tab"),
        13 => "⏎",
        16 => "⇪",
        17 => return t("global.keys.control"),
        18 => return t("global.keys.alt"),
        19 => "PAUSE",
        20 => "CAPS",
        27 => return t("global.keys.escape"),
        32 => return t("global.keys.space"),
        33 => "PGUP",
        34 => "PGDOWN",
        35 => "END",
        36 => "HOME",
        37 => "⬅",
        38 => "⬆",
        39 => "➡",
        40 => "⬇",
        44 => "PRNT",
        45 => "INS",
        46 => "DEL",
        93 => "SEL",
        96..=105 => return format!("NUM {}", code - 96),
        106 => "*",
        107 => "+",
        109 => "-",
        110 => ".",
        111 => "/",
        112..=123 => return format!("F{}", code - 111),
        144 => "NUMLOCK",
        145 => "SCRLOCK",
        182 => "COMP",
        183 => "CALC",
        186 => ";",
        187 => "+",
        188 => ",",
        189 => "-",
        190 => ".",
        191 => "/",
        192 => "`",
        219 => "[",
        220 => "\\",
        221 => "]",
        222 => "'",
        48..=57 | 65..=90 => return (code as u8 as char).to_string(),
        _ => return format!("[{code}]"),
    };
    s.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_codes_round_trip() {
        for code in 1..400u16 {
            assert_eq!(Key::from_code(code).code(), code);
        }
        assert_eq!(Key::from_code(87), Key::Char('W'));
        assert_eq!(Key::from_code(113), Key::F2);
    }

    #[test]
    fn labels_read_as_upstreams() {
        assert_eq!(Key::Plus.label(), "+");
        assert_eq!(Key::Ctrl.label(), "CTRL");
        assert_eq!(Key::Escape.label(), "ESC");
        assert_eq!(Key::Code(114).label(), "F3");
        assert_eq!(Key::Code(100).label(), "NUM 4");
        assert_eq!(Key::Code(250).label(), "[250]");
    }

    #[test]
    fn building_keys_are_the_toolbars() {
        assert_eq!(bindings::building_key("cutter"), Some(Key::Char('5')));
        assert_eq!(bindings::building_key("storage"), Some(Key::Char('Y')));
        assert_eq!(bindings::building_key("hub"), None);
        assert_eq!(bindings::building_key("pipette"), None);
    }
}

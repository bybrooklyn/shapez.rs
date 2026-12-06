//! Keys and mouse buttons, independent of the windowing library, so the
//! game can be driven by a window or by a test script alike.
//!
//! The bindings are upstream's defaults (`KEYMAPPINGS` in
//! `key_action_mapper.js`).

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

/// Upstream's default bindings used here.
pub mod bindings {
    use super::Key;

    // navigation
    pub const MAP_MOVE_UP: Key = Key::Char('W');
    pub const MAP_MOVE_RIGHT: Key = Key::Char('D');
    pub const MAP_MOVE_DOWN: Key = Key::Char('S');
    pub const MAP_MOVE_LEFT: Key = Key::Char('A');
    pub const MAP_MOVE_FASTER: Key = Key::Shift;
    pub const CENTER_MAP: Key = Key::Space;
    pub const MAP_ZOOM_IN: Key = Key::Plus;
    pub const MAP_ZOOM_OUT: Key = Key::Minus;

    // ingame
    pub const MENU_OPEN_SHOP: Key = Key::Char('F');
    pub const MENU_OPEN_STATS: Key = Key::Char('G');
    pub const MENU_CLOSE: Key = Key::Char('Q');
    pub const TOGGLE_HUD: Key = Key::F2;

    // placement
    pub const PIPETTE: Key = Key::Char('Q');
    pub const ROTATE_WHILE_PLACING: Key = Key::Char('R');
    pub const ROTATE_INVERSE_MODIFIER: Key = Key::Shift;
    pub const CYCLE_BUILDING_VARIANTS: Key = Key::Char('T');
    pub const CYCLE_BUILDINGS: Key = Key::Tab;
    pub const SWITCH_DIRECTION_LOCK_SIDE: Key = Key::Char('R');

    // placementModifiers
    pub const LOCK_BELT_DIRECTION: Key = Key::Shift;
    pub const PLACEMENT_DISABLE_AUTO_ORIENTATION: Key = Key::Ctrl;
    pub const PLACE_MULTIPLE: Key = Key::Shift;
    pub const PLACE_INVERSE: Key = Key::Alt;

    // ingame
    pub const SHOW_SHAPE_TOOLTIP: Key = Key::Alt;

    // massSelect
    pub const MASS_SELECT_START: Key = Key::Ctrl;
    pub const MASS_SELECT_SELECT_MULTIPLE: Key = Key::Shift;
    pub const MASS_SELECT_COPY: Key = Key::Char('C');
    pub const MASS_SELECT_CUT: Key = Key::Char('X');
    pub const MASS_SELECT_CLEAR: Key = Key::Char('B');
    pub const CONFIRM_MASS_DELETE: Key = Key::Delete;

    // ingame
    pub const SWITCH_LAYERS: Key = Key::Char('E');

    // general
    pub const BACK: Key = Key::Escape;
    pub const CONFIRM: Key = Key::Enter;

    /// `KEYMAPPINGS.buildings`: the toolbar's keys, by building id.
    pub fn building_key(id: &str) -> Option<Key> {
        Some(Key::Char(match id {
            "belt" => '1',
            "balancer" => '2',
            "underground_belt" => '3',
            "miner" => '4',
            "cutter" => '5',
            "rotator" => '6',
            "stacker" => '7',
            "mixer" => '8',
            "painter" => '9',
            "trash" => '0',
            "storage" => 'Y',
            "reader" => 'U',
            "lever" => 'I',
            "filter" => 'O',
            "display" => 'P',
            _ => return None,
        }))
    }
}

impl Key {
    /// `getStringForKeyCode`: how the key is written on keycaps in the UI.
    pub fn label(self) -> String {
        match self {
            Key::Char(c) => c.to_string(),
            Key::Shift => "⇪".into(),
            Key::Ctrl => "CTRL".into(),
            Key::Alt => "ALT".into(),
            Key::Escape => "ESC".into(),
            Key::Enter => "⏎".into(),
            Key::Space => "SPACE".into(),
            Key::Tab => "TAB".into(),
            Key::ArrowUp => "⬆".into(),
            Key::ArrowDown => "⬇".into(),
            Key::ArrowLeft => "⬅".into(),
            Key::ArrowRight => "➡".into(),
            Key::Plus => "=".into(),
            Key::Minus => "-".into(),
            Key::Delete => "DEL".into(),
            Key::F2 => "F2".into(),
        }
    }
}

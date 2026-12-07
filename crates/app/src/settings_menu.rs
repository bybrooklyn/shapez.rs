//! `HUDSettingsMenu`: the pause menu Escape opens (`settings_menu.js`,
//! `settings_menu.scss`). Three icon buttons in the middle (continue,
//! settings, back to the menu) and the belt, building and playtime counts
//! along the bottom. It pauses the game while open.

use shapez_render::canvas::Canvas;
use shapez_render::draw::{Rect, Rgba};
use shapez_render::format::format_big_number_full;
use shapez_render::strings::{settings_menu as T, x_minutes};
use shapez_render::text::Align;
use shapez_sim::World;

use crate::hud::{DARK_MODAL_BG, MODAL_BG, S, Ui, text_line};

/// The buttons, left to right.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuButton {
    Continue,
    Settings,
    Menu,
}

const BUTTONS: [(MenuButton, &str); 3] = [
    (MenuButton::Continue, "icons/settings_menu_play.png"),
    (MenuButton::Settings, "icons/settings_menu_settings.png"),
    (MenuButton::Menu, "icons/settings_menu_exit.png"),
];

/// What `show()` counted.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Stats {
    belts: usize,
    buildings: usize,
    minutes: u64,
}

#[derive(Debug, Clone, Default)]
pub struct SettingsMenu {
    pub visible: bool,
    /// The dark theme: `.ingameDialog`'s darker background.
    pub dark: bool,
    /// When it was last shown (real time), for its fade-in.
    shown_at: f64,
    stats: Stats,
    /// The button (index) under a press, if one is held.
    pressed: Option<Option<usize>>,
    /// The buttons' hover and press transitions.
    fx: crate::press::Fx<usize>,
}

impl SettingsMenu {
    /// `show()`: counts belts, other buildings and minutes played.
    pub fn show(&mut self, world: &World, now: f64) {
        self.visible = true;
        self.shown_at = now;
        self.pressed = None;
        let belts = world.entities.iter().filter(|e| e.belt.is_some()).count();
        self.stats = Stats {
            belts,
            buildings: world.entities.len() - belts,
            minutes: (world.time.now() / 60.0).ceil() as u64,
        };
    }

    pub fn close(&mut self) {
        self.visible = false;
        self.pressed = None;
    }

    /// The buttons' boxes: `3.5rem` icons with `padding: 0.3rem 1rem`,
    /// `5rem` apart, the row centered with a `-1rem` top margin.
    fn button_rects(ui: &Ui) -> [Rect; 3] {
        let r = |v: f32| ui.r(v);
        let (bw, bh) = (r(5.5), r(4.1));
        let row_w = 3.0 * bw + 2.0 * r(5.0);
        let x0 = (ui.w - row_w) / 2.0;
        let top = (ui.h - (bh - r(1.0))) / 2.0 - r(1.0);
        std::array::from_fn(|i| Rect::new(x0 + i as f32 * (bw + r(5.0)), top, bw, bh))
    }

    fn button_at(ui: &Ui, pos: [f32; 2]) -> Option<usize> {
        Self::button_rects(ui)
            .iter()
            .position(|b| b.contains(pos[0], pos[1]))
    }

    /// A press while open: the menu covers the screen, so it takes it.
    pub fn mouse_down(&mut self, canvas: &Canvas, pos: [f32; 2]) -> bool {
        if !self.visible {
            return false;
        }
        let ui = Ui::new(canvas.camera.viewport);
        let button = Self::button_at(&ui, pos);
        if button.is_some() {
            crate::audio::play(crate::audio::Sound::UiClick);
        }
        self.pressed = Some(button);
        true
    }

    /// Leaving the held button cancels its press (`mouseout`).
    pub fn mouse_move(&mut self, canvas: &Canvas, pos: [f32; 2]) {
        if !self.visible {
            return;
        }
        let ui = Ui::new(canvas.camera.viewport);
        if let Some(Some(p)) = self.pressed
            && Self::button_at(&ui, pos) != Some(p)
        {
            self.pressed = None;
        }
    }

    /// A release over the button that was pressed clicks it.
    pub fn mouse_up(&mut self, canvas: &Canvas, pos: [f32; 2]) -> Option<MenuButton> {
        let pressed = self.pressed.take()??;
        let ui = Ui::new(canvas.camera.viewport);
        (Self::button_at(&ui, pos) == Some(pressed)).then_some(BUTTONS[pressed].0)
    }

    pub fn draw(&self, canvas: &mut Canvas, mouse: Option<[f32; 2]>, now: f64) {
        if !self.visible {
            return;
        }
        let ui = Ui::new(canvas.camera.viewport);
        let r = |v: f32| ui.r(v);
        // `.ingameDialog`'s entrance (it has no `.dialogInner`).
        let (k, opacity, _) = crate::dialogs::entrance(now - self.shown_at);
        let full = Rect::new(0.0, 0.0, ui.w, ui.h);
        canvas.backdrop_blur(full, r(0.3));
        let modal = if self.dark { DARK_MODAL_BG } else { MODAL_BG };
        canvas.fill(S, full, modal.with_alpha(k * opacity));
        let rects = Self::button_rects(&ui);
        let icon = r(4.1);
        for (i, (rect, (_, path))) in rects.iter().zip(BUTTONS).enumerate() {
            let hover = mouse.is_some_and(|m| rect.contains(m[0], m[1]));
            // `opacity: 0.8`, 0.6 under the mouse over 0.12s; `.pressed`
            // scales to 0.98 at once.
            let a = self.fx.get(
                &i,
                hover,
                self.pressed == Some(Some(i)),
                crate::press::Timing::STYLED,
                now,
            );
            let alpha = a.hover_mix(0.8, 0.6) * opacity;
            let start = canvas.list.len();
            // `background: url() center top / contain no-repeat`.
            let px = icon.round() as u32;
            if let Some(region) = canvas.assets.ui_image_inverted(path, px, px) {
                canvas.sprite(
                    S,
                    &region,
                    Rect::new(rect.x + (rect.w - icon) / 2.0, rect.y, icon, icon),
                    Rgba::WHITE.with_alpha(alpha),
                );
            }
            crate::press::scale_drawn(canvas, start, *rect, a.scale(0.98));
        }
        // `.statsElement`: three equal columns 3rem from the edges, a label
        // (`PlainText`, uppercase, half opacity) over a value (`Heading`).
        let stats = [
            (
                T::belts_placed(),
                format_big_number_full(self.stats.belts as u64),
            ),
            (
                T::buildings_placed(),
                format_big_number_full(self.stats.buildings as u64),
            ),
            (
                T::playtime(),
                x_minutes().replace("<x>", &self.stats.minutes.to_string()),
            ),
        ];
        let col_w = (ui.w - r(6.0)) / 3.0;
        let value_top = ui.h - r(3.0) - r(2.1);
        let label_top = value_top - r(1.7);
        for (i, (label, value)) in stats.iter().enumerate() {
            let cx = r(3.0) + col_w * (i as f32 + 0.5);
            text_line(
                canvas,
                &label.to_uppercase(),
                cx,
                label_top,
                r(1.7),
                r(1.3),
                false,
                Rgba::WHITE.with_alpha(0.5 * opacity),
                Align::Center,
            );
            text_line(
                canvas,
                value,
                cx,
                value_top,
                r(2.1),
                r(1.9),
                false,
                Rgba::WHITE.with_alpha(opacity),
                Align::Center,
            );
        }
    }

    /// The box of a button (for tests and tools).
    pub fn button_rect(canvas: &Canvas, button: MenuButton) -> Rect {
        let ui = Ui::new(canvas.camera.viewport);
        let i = BUTTONS.iter().position(|(b, _)| *b == button).unwrap();
        Self::button_rects(&ui)[i]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shapez_sim::Improvements;

    #[test]
    fn buttons_sit_where_upstream_puts_them() {
        // Measured in upstream at 1280x720: continue at (458.78, 325.13),
        // 75.22 x 56.06; settings at x 602.39; menu at x 746.
        let ui = Ui::new([1280.0, 720.0]);
        let [a, b, c] = SettingsMenu::button_rects(&ui);
        for (got, want) in [
            (a.x, 458.78),
            (a.y, 325.13),
            (a.w, 75.22),
            (a.h, 56.06),
            (b.x, 602.39),
            (c.x, 746.0),
        ] {
            assert!((got - want).abs() < 0.1, "{got} vs {want}");
        }
    }

    #[test]
    fn show_counts_belts_and_buildings() {
        let world = World::new_game(1234, 60.0, Improvements::default());
        let mut menu = SettingsMenu::default();
        menu.show(&world, 0.0);
        assert!(menu.visible);
        // A fresh game has the hub and nothing else.
        assert_eq!(
            menu.stats,
            Stats {
                belts: 0,
                buildings: 1,
                minutes: 0
            }
        );
    }
}

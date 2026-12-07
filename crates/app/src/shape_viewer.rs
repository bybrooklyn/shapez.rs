//! `hud/parts/shape_viewer.js` and `css/ingame_hud/shape_viewer.scss`:
//! the "Layers" dialog that the info buttons of the shop's requirements and
//! of the pinned shapes open. Each layer on its own grey card, top layer
//! first, its four quadrants labelled with their color (or "Empty"), and a
//! button that copies the shape's key.

use shapez_render::canvas::Canvas;
use shapez_render::draw::{Rect, Rgba};
use shapez_render::text::Align;
use shapez_render::translations::t;
use shapez_sim::shape::Shape;

use crate::color_blind::color_name;
use crate::hud::{BODY_TEXT, DARK_DIALOG_BG, DARK_MODAL_BG, MODAL_BG, S, Ui, text_line};

/// `$colorBlueBright`.
const BUTTON_BG: Rgba = Rgba::from_rgba(74, 151, 223, 1.0);

/// The viewer while it shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapeViewer {
    /// `currentShapeKey`'s shape.
    pub shape: Shape,
}

/// Where everything is, in screen pixels.
pub struct Layout {
    pub inner: Rect,
    pub title_top: f32,
    pub close: Rect,
    /// One card per layer, top layer first (`layers.length - 1` down to 0).
    pub layers: Vec<(usize, Rect)>,
    pub copy: Rect,
}

impl ShapeViewer {
    /// `renderForShape(definition)`.
    pub fn new(shape: Shape) -> ShapeViewer {
        ShapeViewer { shape }
    }

    /// The close and copy buttons (for tests and tools).
    pub fn buttons(&self, canvas: &Canvas) -> (Rect, Rect) {
        let layout = self.layout(canvas, &Ui::new(canvas.camera.viewport));
        (layout.close, layout.copy)
    }

    pub(crate) fn layout(&self, canvas: &Canvas, ui: &Ui) -> Layout {
        let r = |v: f32| ui.r(v);
        let n = self.shape.num_layers();
        // `[data-layers="3"], [data-layers="4"]`: two 17rem columns.
        let wide = n >= 3;
        let content_w = if wide { r(34.0) } else { r(15.0) };
        let gap = if wide { r(1.5) } else { r(1.0) };
        let rows = if wide { n.div_ceil(2) } else { n };
        let render_h = rows as f32 * r(10.0) + rows.saturating_sub(1) as f32 * gap;
        let copy_text = t("ingame.shapeViewer.copyKey").to_uppercase();
        // `.styledButton` with `PlainText`: 1.7rem line, 0.3rem 1rem padding.
        let copy_w = canvas.measure(S, &copy_text, r(1.3), false) + r(2.0);
        let copy_h = r(1.7) + r(0.6);
        let pad = r(1.2);
        let w = content_w + 2.0 * pad;
        let h = pad + r(2.1) + r(1.0) + render_h + r(1.0) + copy_h + pad;
        let inner = Rect::new(
            ((ui.w - w) / 2.0).max(0.0).round(),
            ((ui.h - h) / 2.0).max(0.0).round(),
            w,
            h,
        );
        let title_top = inner.y + pad;
        let close = Rect::new(
            inner.x + w - pad - r(2.0),
            title_top + (r(2.1) - r(2.0)) / 2.0,
            r(2.0),
            r(2.0),
        );
        let content_top = title_top + r(2.1) + r(1.0);
        let left = inner.x + pad;
        let layers = (0..n)
            .rev()
            .enumerate()
            .map(|(k, layer)| {
                let (col, row) = if wide { (k % 2, k / 2) } else { (0, k) };
                // `place-items: center` in a 17rem column.
                let x = if wide {
                    left + col as f32 * r(17.0) + r(1.0)
                } else {
                    left
                };
                let y = content_top + row as f32 * (r(10.0) + gap);
                (layer, Rect::new(x, y, r(15.0), r(10.0)))
            })
            .collect();
        let copy = Rect::new(
            left + content_w - copy_w,
            content_top + render_h + r(1.0),
            copy_w,
            copy_h,
        );
        Layout {
            inner,
            title_top,
            close,
            layers,
            copy,
        }
    }

    pub(crate) fn draw(
        &self,
        canvas: &mut Canvas,
        ui: &Ui,
        dark: bool,
        // The close (`true`) or copy button's hover and press amounts.
        button: &dyn Fn(bool, &Rect) -> crate::press::Amounts,
        since_shown: f64,
    ) {
        let r = |v: f32| ui.r(v);
        let (k, element, inner_fade) = crate::dialogs::entrance(since_shown);
        // `.ingameDialog.visible`: blurred and dimmed behind.
        let screen = Rect::new(0.0, 0.0, ui.w, ui.h);
        canvas.backdrop_blur(screen, r(0.3));
        let modal = if dark { DARK_MODAL_BG } else { MODAL_BG };
        canvas.fill(S, screen, modal.with_alpha(k * element));
        let layout = self.layout(canvas, ui);
        let inner = layout.inner;
        let inner_start = canvas.list.len();
        // box-shadow: 0 0.5rem 1.5rem rgba(0, 0, 0, 0.1)
        let (shadow, margin) =
            canvas
                .assets
                .box_shadow(inner.w, inner.h, r(0.6), 0.0, r(1.5), r(0.5));
        canvas.sprite(
            S,
            &shadow,
            Rect::new(
                inner.x - margin,
                inner.y + r(0.5) - margin,
                shadow.w as f32,
                shadow.h as f32,
            ),
            Rgba::from_rgba(0, 0, 0, 0.1),
        );
        canvas.rounded_rect(
            S,
            inner,
            r(0.6),
            if dark { DARK_DIALOG_BG } else { Rgba::WHITE },
        );
        // The title and its close button are inverted in the dark theme.
        let title_start = canvas.list.len();
        text_line(
            canvas,
            &t("ingame.shapeViewer.title").to_uppercase(),
            inner.x + r(1.2),
            layout.title_top,
            r(2.1),
            r(1.9),
            false,
            BODY_TEXT,
            Align::Left,
        );
        let (cx, cy) = layout.close.center();
        // `.closeButton`: 0.7, 0.4 under the mouse over 0.2s; pressed
        // scale(0.98) at once.
        let ca = button(true, &layout.close);
        let close_start = canvas.list.len();
        canvas.named_centered(
            S,
            "ui/close",
            cx,
            cy,
            layout.close.w * 0.8,
            ca.hover_mix(0.7, 0.4),
        );
        crate::press::scale_drawn(canvas, close_start, layout.close, ca.scale(0.98));
        if dark {
            canvas.list.invert_from(title_start);
        }

        let text = if dark { Rgba::hex(0xaaaaaa) } else { BODY_TEXT };
        let card = if dark {
            Rgba::from_rgba(0, 10, 20, 0.2)
        } else {
            Rgba::hex(0xeeeeee)
        };
        let arrow = if dark {
            Rgba::from_rgba(255, 255, 255, 0.5)
        } else {
            Rgba::from_rgba(0, 10, 20, 0.5)
        };
        let empty = t("ingame.shapeViewer.empty").to_uppercase();
        let layers = self.shape.layers();
        for &(index, rect) in &layout.layers {
            canvas.rounded_rect(S, rect, r(0.6), card);
            // `thisLayerOnly`: empty layers below, so it is drawn at its
            // own layer's size.
            let only = Shape::layer_only(&self.shape, index);
            let (mx, my) = rect.center();
            canvas.shape(S, &only, mx, my, r(5.0), 1.0);
            for (quad, contents) in layers[index].iter().enumerate() {
                let label = match contents {
                    Some(part) => color_name(part.color).to_uppercase(),
                    None => empty.clone(),
                };
                // `.quad-N`: a corner of the card, 0.6rem in; the label in
                // the corner and a 2.3rem line pointing at the middle.
                let right = quad <= 1;
                let bottom = quad == 1 || quad == 2;
                let (x, align) = if right {
                    (rect.x + rect.w - r(0.6), Align::Right)
                } else {
                    (rect.x + r(0.6), Align::Left)
                };
                let top = if bottom {
                    rect.y + rect.h - r(0.6) - r(1.3)
                } else {
                    rect.y + r(0.6)
                };
                text_line(canvas, &label, x, top, r(1.3), r(0.9), false, text, align);
                let lx = if right {
                    rect.x + r(7.5) + r(0.9) + r(1.15)
                } else {
                    rect.x + r(7.5) - r(0.9) - r(1.15)
                };
                let ly = if bottom {
                    rect.y + r(5.0) + r(2.05) + r(0.05)
                } else {
                    rect.y + r(5.0) - r(2.05) - r(0.05)
                };
                let angle = [-45.0f32, 45.0, 135.0, 225.0][quad].to_radians();
                let line = Rect::new(lx - r(1.15), ly - r(0.05), r(2.3), r(0.1));
                canvas.list.fill_rotated(S, line, angle, arrow);
            }
        }

        let copy = layout.copy;
        // A `.styledButton`: 0.9 under the mouse over 0.12s.
        let a = button(false, &copy);
        let opacity = a.hover_mix(1.0, 0.9);
        let copy_start = canvas.list.len();
        canvas.rounded_rect(S, copy, r(0.48), BUTTON_BG.with_alpha(opacity));
        text_line(
            canvas,
            &t("ingame.shapeViewer.copyKey").to_uppercase(),
            copy.x + copy.w / 2.0,
            copy.y + r(0.3),
            r(1.7),
            r(1.3),
            false,
            Rgba::WHITE.with_alpha(opacity),
            Align::Center,
        );
        crate::press::scale_drawn(canvas, copy_start, copy, a.scale(0.98));
        canvas.list.fade_from(inner_start, inner_fade * element);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_or_four_layers_go_two_to_a_row() {
        let ui = Ui {
            rem: 10.0,
            w: 1280.0,
            h: 720.0,
        };
        let mut list = shapez_render::draw::DrawList::default();
        let mut assets = shapez_render::assets::Assets::load_default().expect("assets");
        let canvas = Canvas::new(
            &mut list,
            &mut assets,
            shapez_render::camera::Camera {
                center: [0.0, 0.0],
                zoom: 1.0,
                viewport: [1280.0, 720.0],
            },
            1.0,
        );
        let one = ShapeViewer::new(Shape::parse("CuCuCuCu").unwrap()).layout(&canvas, &ui);
        assert_eq!(one.layers.len(), 1);
        assert_eq!(one.inner.w, 150.0 + 24.0);
        let three = ShapeViewer::new(Shape::parse("CuCuCuCu:RrRr----:Sg------").unwrap())
            .layout(&canvas, &ui);
        // Top layer first: 2 and 1 side by side, 0 under 2.
        let order: Vec<usize> = three.layers.iter().map(|l| l.0).collect();
        assert_eq!(order, [2, 1, 0]);
        assert_eq!(three.inner.w, 340.0 + 24.0);
        assert_eq!(three.layers[0].1.y, three.layers[1].1.y);
        assert_eq!(three.layers[2].1.x, three.layers[0].1.x);
        assert_eq!(three.layers[2].1.y - three.layers[0].1.y, 100.0 + 15.0);
    }
}

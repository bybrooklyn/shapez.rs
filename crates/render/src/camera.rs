//! The camera (`camera.js`): a center in world pixels and a zoom level,
//! where zoom 2 draws everything twice as large.

/// Upstream `globalConfig.tileSize`.
pub const TILE_SIZE: f32 = 32.0;

/// The regular game mode's `getMinimumZoom()` and `getMaximumZoom()`.
pub const MIN_ZOOM: f32 = 0.06;
pub const MAX_ZOOM: f32 = 3.5;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    /// World pixel at the center of the screen.
    pub center: [f32; 2],
    pub zoom: f32,
    /// Viewport size in logical pixels.
    pub viewport: [f32; 2],
}

impl Camera {
    pub fn new(viewport: [f32; 2]) -> Camera {
        Camera {
            center: [0.0, 0.0],
            zoom: Camera::initial_zoom(viewport),
            viewport,
        }
    }

    /// `findInitialZoom()`: about 18 tiles across the shorter side.
    pub fn initial_zoom(viewport: [f32; 2]) -> f32 {
        let desired = if viewport[0] < 1000.0 { 12.0 } else { 18.0 } * TILE_SIZE;
        (viewport[0] / desired)
            .min(viewport[1] / desired)
            .clamp(MIN_ZOOM, MAX_ZOOM)
    }

    pub fn world_to_screen(&self, wx: f32, wy: f32) -> (f32, f32) {
        (
            (wx - self.center[0]) * self.zoom + self.viewport[0] / 2.0,
            (wy - self.center[1]) * self.zoom + self.viewport[1] / 2.0,
        )
    }

    pub fn screen_to_world(&self, sx: f32, sy: f32) -> (f32, f32) {
        (
            (sx - self.viewport[0] / 2.0) / self.zoom + self.center[0],
            (sy - self.viewport[1] / 2.0) / self.zoom + self.center[1],
        )
    }

    /// The tile under a screen point.
    pub fn screen_to_tile(&self, sx: f32, sy: f32) -> (i32, i32) {
        let (wx, wy) = self.screen_to_world(sx, sy);
        (
            (wx / TILE_SIZE).floor() as i32,
            (wy / TILE_SIZE).floor() as i32,
        )
    }

    /// The visible world rectangle: x, y, w, h in world pixels.
    pub fn visible_world(&self) -> [f32; 4] {
        let w = self.viewport[0] / self.zoom;
        let h = self.viewport[1] / self.zoom;
        [self.center[0] - w / 2.0, self.center[1] - h / 2.0, w, h]
    }

    /// Visible tiles, inclusive: min x, min y, max x, max y.
    pub fn visible_tiles(&self) -> [i32; 4] {
        let [x, y, w, h] = self.visible_world();
        [
            (x / TILE_SIZE).floor() as i32,
            (y / TILE_SIZE).floor() as i32,
            ((x + w) / TILE_SIZE).floor() as i32,
            ((y + h) / TILE_SIZE).floor() as i32,
        ]
    }

    /// Zooms by `factor` keeping the world point under `(sx, sy)` fixed.
    pub fn zoom_at(&mut self, factor: f32, sx: f32, sy: f32) {
        let before = self.screen_to_world(sx, sy);
        self.zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        let after = self.screen_to_world(sx, sy);
        self.center[0] += before.0 - after.0;
        self.center[1] += before.1 - after.1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_and_world_round_trip() {
        let mut cam = Camera::new([1280.0, 720.0]);
        cam.center = [100.0, -40.0];
        let (sx, sy) = cam.world_to_screen(37.0, 12.0);
        let (wx, wy) = cam.screen_to_world(sx, sy);
        assert!((wx - 37.0).abs() < 1e-3 && (wy - 12.0).abs() < 1e-3);
        let (bx, by) = cam.screen_to_world(300.0, 200.0);
        cam.zoom_at(1.2, 300.0, 200.0);
        let (ax, ay) = cam.screen_to_world(300.0, 200.0);
        assert!((ax - bx).abs() < 1e-3 && (ay - by).abs() < 1e-3);
    }

    #[test]
    fn initial_zoom_is_upstreams() {
        // 1920x1080: 1080 / (18 * 32).
        assert!((Camera::initial_zoom([1920.0, 1080.0]) - 1.875).abs() < 1e-6);
    }
}

//! Moving the camera: dragging with inertia, the mouse wheel, the keyboard,
//! screen-edge panning, and animated zoom and centering (`camera.js`).

use shapez_render::camera::{Camera, MAX_ZOOM, MIN_ZOOM};

const VELOCITY_SMOOTHING: f32 = 0.5;
const VELOCITY_FADE: f32 = 0.98;
const VELOCITY_STRENGTH: f32 = 0.4;
const VELOCITY_MAX: f32 = 20.0;
const TICKS_BEFORE_ERASING_VELOCITY: u32 = 10;

/// The settings the camera reads (`scrollWheelSensitivity`,
/// `movementSpeed`, `zoomToCursor`, `enableMousePan`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ControlPrefs {
    pub scroll_wheel_sensitivity: f32,
    pub movement_speed: f32,
    pub zoom_to_cursor: bool,
    pub mouse_pan: bool,
}

impl Default for ControlPrefs {
    fn default() -> Self {
        ControlPrefs {
            scroll_wheel_sensitivity: 1.0,
            movement_speed: 1.0,
            zoom_to_cursor: true,
            mouse_pan: true,
        }
    }
}

/// Which movement keys are held.
#[derive(Debug, Clone, Copy, Default)]
pub struct MoveKeys {
    pub up: bool,
    pub down: bool,
    pub left: bool,
    pub right: bool,
    pub faster: bool,
}

/// The camera's input state (the parts of upstream's `Camera` that aren't
/// the view itself).
#[derive(Debug, Clone, Default)]
pub struct CameraControls {
    pub currently_moving: bool,
    /// `currentlyPinching`: two fingers on the screen.
    pub currently_pinching: bool,
    /// `lastPinchPositions`.
    last_pinch_positions: Option<[[f32; 2]; 2]>,
    last_moving_position: Option<[f32; 2]>,
    last_moving_position_last_tick: Option<[f32; 2]>,
    num_ticks_standing_still: u32,
    update_time_bucket: f32,
    touch_post_move_velocity: [f32; 2],
    /// `desiredCenter`: where an animation is taking the camera.
    pub desired_center: Option<[f32; 2]>,
    /// `desiredZoom`.
    pub desired_zoom: Option<f32>,
    pub prefs: ControlPrefs,
    pub limits: CameraLimits,
}

/// The game mode's camera limits (`getMinimumZoom`, `getMaximumZoom`,
/// `getCameraBounds`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraLimits {
    pub min_zoom: f32,
    pub max_zoom: f32,
    /// x, y, w, h in world pixels the center stays inside, or `None`.
    pub bounds: Option<[f32; 4]>,
}

impl Default for CameraLimits {
    fn default() -> Self {
        CameraLimits {
            min_zoom: MIN_ZOOM,
            max_zoom: MAX_ZOOM,
            bounds: None,
        }
    }
}

impl CameraControls {
    fn clamp_zoom(&self, z: f32) -> f32 {
        z.clamp(self.limits.min_zoom, self.limits.max_zoom)
    }

    /// `clampZoomLevel`.
    pub fn clamp_zoom_level(&mut self, camera: &mut Camera) {
        camera.zoom = self.clamp_zoom(camera.zoom);
        self.desired_zoom = self.desired_zoom.map(|z| self.clamp_zoom(z));
    }

    /// `clampToBounds`.
    pub fn clamp_to_bounds(&self, camera: &mut Camera) {
        if let Some([x, y, w, h]) = self.limits.bounds {
            camera.center[0] = camera.center[0].clamp(x, x + w);
            camera.center[1] = camera.center[1].clamp(y, y + h);
        }
    }

    /// `combinedSingleTouchStartHandler` after nobody else took the press.
    pub fn start_drag(&mut self, pos: [f32; 2]) {
        self.touch_post_move_velocity = [0.0, 0.0];
        self.currently_moving = true;
        self.last_moving_position = Some(pos);
        self.last_moving_position_last_tick = None;
        self.num_ticks_standing_still = 0;
    }

    /// `combinedSingleTouchMoveHandler` after nobody else took the move.
    pub fn drag(&mut self, camera: &mut Camera, pos: [f32; 2]) {
        if !self.currently_moving {
            return;
        }
        let last = self.last_moving_position.unwrap_or(pos);
        let delta = [
            (last[0] - pos[0]) / camera.zoom,
            (last[1] - pos[1]) / camera.zoom,
        ];
        camera.center[0] += delta[0];
        camera.center[1] += delta[1];
        let v = &mut self.touch_post_move_velocity;
        v[0] = v[0] * VELOCITY_SMOOTHING + delta[0] * (1.0 - VELOCITY_SMOOTHING);
        v[1] = v[1] * VELOCITY_SMOOTHING + delta[1] * (1.0 - VELOCITY_SMOOTHING);
        self.last_moving_position = Some(pos);
        self.desired_center = None;
        // `onMouseMove` clamps everything afterwards.
        self.clamp_zoom_level(camera);
        self.clamp_to_bounds(camera);
    }

    /// `onTouchStart` with two touches: pinching instead of moving.
    pub fn start_pinch(&mut self, touches: [[f32; 2]; 2]) {
        self.touch_post_move_velocity = [0.0, 0.0];
        self.currently_moving = false;
        self.currently_pinching = true;
        self.last_pinch_positions = Some(touches);
    }

    /// `onTouchMove` with two touches: pans by the move of their middle
    /// and zooms by the change of their distance, around that middle.
    pub fn pinch(&mut self, camera: &mut Camera, touches: [[f32; 2]; 2]) {
        if self.currently_pinching
            && let Some(last) = self.last_pinch_positions
        {
            let dist = |p: [[f32; 2]; 2]| (p[0][0] - p[1][0]).hypot(p[0][1] - p[1][1]);
            let mid = |p: [[f32; 2]; 2]| [(p[0][0] + p[1][0]) / 2.0, (p[0][1] + p[1][1]) / 2.0];
            // `Math.max` keeps a zero distance from making the zoom NaN.
            let difference = dist(touches) / dist(last).max(0.001);
            let (old_center, center) = (mid(last), mid(touches));
            camera.center[0] += (old_center[0] - center[0]) / camera.zoom;
            camera.center[1] += (old_center[1] - center[1]) / camera.zoom;
            let center = [
                center[0] - camera.viewport[0] / 2.0,
                center[1] - camera.viewport[1] / 2.0,
            ];
            camera.zoom *= difference;
            // Stick to the pivot (before the clamp, as upstream).
            camera.center[0] += center[0] * (difference - 1.0) / camera.zoom;
            camera.center[1] += center[1] * (difference - 1.0) / camera.zoom;
            self.last_pinch_positions = Some(touches);
            self.desired_zoom = None;
        }
        self.clamp_zoom_level(camera);
    }

    /// `combinedSingleTouchStopHandler`.
    pub fn stop_drag(&mut self) {
        if self.currently_moving || self.currently_pinching {
            self.currently_moving = false;
            self.currently_pinching = false;
            self.last_pinch_positions = None;
            self.last_moving_position = None;
            self.last_moving_position_last_tick = None;
            self.num_ticks_standing_still = 0;
        }
    }

    /// `onMouseWheel`: zooms, towards the cursor with `zoomToCursor`.
    /// `zoom_in` is `deltaY < 0`.
    pub fn wheel(&mut self, camera: &mut Camera, zoom_in: bool, mouse: Option<[f32; 2]>) {
        let prev = camera.zoom;
        let scale = 1.0 + 0.15 * self.prefs.scroll_wheel_sensitivity;
        camera.zoom = self.clamp_zoom(if zoom_in {
            camera.zoom * scale
        } else {
            camera.zoom / scale
        });
        self.desired_zoom = None;
        // Without `zoomToCursor`, around the middle of the screen.
        let mouse = if self.prefs.zoom_to_cursor {
            mouse
        } else {
            Some([camera.viewport[0] / 2.0, camera.viewport[1] / 2.0])
        };
        if let Some(m) = mouse {
            let (wx, wy) = camera.screen_to_world(m[0], m[1]);
            let actual = camera.zoom / prev - 1.0;
            camera.center[0] += (wx - camera.center[0]) * actual;
            camera.center[1] += (wy - camera.center[1]) * actual;
            self.desired_center = None;
        }
    }

    /// `mapZoomIn` / `mapZoomOut`.
    pub fn zoom_key(&mut self, camera: &Camera, zoom_in: bool) {
        let z = if zoom_in {
            camera.zoom * 1.2
        } else {
            camera.zoom / 1.2
        };
        self.desired_zoom = Some(self.clamp_zoom(z));
    }

    /// `setDesiredCenter` plus `setDesiredZoom` (a waypoint click).
    pub fn move_to(&mut self, center: [f32; 2], zoom: f32) {
        self.desired_center = Some(center);
        self.currently_moving = false;
        self.desired_zoom = Some(zoom);
    }

    /// `centerOnMap`.
    pub fn center_on_map(&mut self) {
        self.desired_center = Some([0.0, 0.0]);
    }

    /// `update(dt)`: runs the camera physics at 240 steps per second.
    /// `edge_pan` is whether screen-edge panning may run this frame (window
    /// focused, no dialog open).
    pub fn update(
        &mut self,
        camera: &mut Camera,
        dt_ms: f32,
        keys: MoveKeys,
        mouse: Option<[f32; 2]>,
        edge_pan: bool,
    ) {
        self.update_time_bucket += dt_ms.min(33.0);
        let step = 1000.0 / (60.0 * 4.0);
        while self.update_time_bucket > step {
            self.update_time_bucket -= step;
            self.update_panning(camera, step);
            if edge_pan {
                self.update_mouse_panning(camera, step, mouse);
            }
            self.update_zooming(camera);
            self.update_centering(camera, step);
            self.update_keyboard_force(camera, step, keys);
        }
        self.clamp_zoom_level(camera);
    }

    fn update_panning(&mut self, camera: &mut Camera, _dt: f32) {
        let v = &mut self.touch_post_move_velocity;
        v[0] *= VELOCITY_FADE;
        v[1] *= VELOCITY_FADE;
        if self.currently_moving && self.desired_center.is_none() {
            if self.last_moving_position_last_tick.is_some()
                && self.last_moving_position_last_tick == self.last_moving_position
            {
                self.num_ticks_standing_still += 1;
            } else {
                self.num_ticks_standing_still = 0;
            }
            self.last_moving_position_last_tick = self.last_moving_position;
            if self.num_ticks_standing_still >= TICKS_BEFORE_ERASING_VELOCITY {
                *v = [0.0, 0.0];
            }
        }
        if !self.currently_moving {
            let len = (v[0] * v[0] + v[1] * v[1]).sqrt();
            if len >= VELOCITY_MAX {
                v[0] = v[0] * VELOCITY_MAX / len;
                v[1] = v[1] * VELOCITY_MAX / len;
            }
            camera.center[0] += v[0] * VELOCITY_STRENGTH;
            camera.center[1] += v[1] * VELOCITY_STRENGTH;
            // Nothing upstream sets `desiredPan`, so it stays zero.
            self.clamp_to_bounds(camera);
        }
    }

    fn update_mouse_panning(&mut self, camera: &mut Camera, dt: f32, mouse: Option<[f32; 2]>) {
        let Some(m) = mouse else { return };
        if !self.prefs.mouse_pan {
            return;
        }
        if self.desired_center.is_some() || self.desired_zoom.is_some() || self.currently_moving {
            return;
        }
        let [w, h] = camera.viewport;
        if m[0] < 0.0 || m[1] < 0.0 || m[0] > w || m[1] > h {
            return;
        }
        let area = 2.0;
        let mut pan = [0.0f32, 0.0];
        if m[0] < area {
            pan[0] -= 1.0;
        }
        if m[0] > w - area {
            pan[0] += 1.0;
        }
        if m[1] < area {
            pan[1] -= 1.0;
        }
        if m[1] > h - area {
            pan[1] += 1.0;
        }
        let f = 0.5 * dt / camera.zoom * self.prefs.movement_speed;
        camera.center[0] += pan[0] * f;
        camera.center[1] += pan[1] * f;
        self.clamp_to_bounds(camera);
    }

    fn update_zooming(&mut self, camera: &mut Camera) {
        if let Some(desired) = self.desired_zoom {
            let diff = camera.zoom - desired;
            if diff.abs() > 0.0001 {
                let fade = if diff > 0.0 { 0.9 } else { 0.94 };
                camera.zoom = camera.zoom * fade + desired * (1.0 - fade);
            } else {
                camera.zoom = desired;
                self.desired_zoom = None;
            }
        }
    }

    fn update_centering(&mut self, camera: &mut Camera, dt: f32) {
        if self.currently_moving {
            return;
        }
        if let Some(desired) = self.desired_center {
            let d = [desired[0] - camera.center[0], desired[1] - camera.center[1]];
            let len = (d[0] * d[0] + d[1] * d[1]).sqrt();
            if len > 1.0 / camera.zoom {
                let f = (dt * 0.008).min(1.0);
                camera.center[0] += d[0] * f;
                camera.center[1] += d[1] * f;
            } else {
                self.desired_center = None;
            }
        }
    }

    fn update_keyboard_force(&mut self, camera: &mut Camera, dt: f32, keys: MoveKeys) {
        if self.currently_moving || self.desired_center.is_some() {
            return;
        }
        let limiting = camera.viewport[0].min(camera.viewport[1]);
        let amount = (limiting / 2048.0) * dt / camera.zoom;
        let mut fx = 0.0;
        let mut fy = 0.0;
        if keys.up {
            fy -= 1.0;
        }
        if keys.down {
            fy += 1.0;
        }
        if keys.left {
            fx -= 1.0;
        }
        if keys.right {
            fx += 1.0;
        }
        let speed = self.prefs.movement_speed * if keys.faster { 4.0 } else { 1.0 };
        camera.center[0] += amount * fx * speed;
        camera.center[1] += amount * fy * speed;
        self.clamp_to_bounds(camera);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puzzle_limits_clamp_zoom_and_center() {
        let mut cam = Camera::new([1280.0, 720.0]);
        let mut c = CameraControls {
            limits: CameraLimits {
                min_zoom: 1.0,
                max_zoom: 4.0,
                bounds: Some([-448.0, -416.0, 896.0, 832.0]),
            },
            ..Default::default()
        };
        cam.zoom = 0.5;
        c.start_drag([0.0, 0.0]);
        c.drag(&mut cam, [-5000.0, 5000.0]);
        assert_eq!(cam.zoom, 1.0);
        assert_eq!(cam.center, [448.0, -416.0]);
        for _ in 0..40 {
            c.wheel(&mut cam, true, None);
        }
        assert!(cam.zoom <= 4.0);
        c.stop_drag();
        let keys = MoveKeys {
            left: true,
            ..Default::default()
        };
        for _ in 0..1800 {
            c.update(&mut cam, 1000.0 / 60.0, keys, None, false);
        }
        assert_eq!(cam.center[0], -448.0);
    }

    #[test]
    fn keyboard_moves_by_upstreams_rate() {
        // 1280x720 at zoom 1: 720 / 2048 px per ms, 1 second -> ~351.6 px.
        let mut cam = Camera::new([1280.0, 720.0]);
        cam.zoom = 1.0;
        let mut c = CameraControls::default();
        let keys = MoveKeys {
            right: true,
            ..Default::default()
        };
        for _ in 0..60 {
            c.update(&mut cam, 1000.0 / 60.0, keys, None, false);
        }
        let expected = 720.0 / 2048.0 * 1000.0;
        // The bucket keeps up to one step back.
        assert!(
            (cam.center[0] - expected).abs() < 720.0 / 2048.0 * 4.2 + 0.01,
            "{}",
            cam.center[0]
        );
    }

    #[test]
    fn wheel_keeps_the_point_under_the_cursor() {
        let mut cam = Camera::new([1280.0, 720.0]);
        let mut c = CameraControls::default();
        let mouse = [300.0, 200.0];
        let before = cam.screen_to_world(mouse[0], mouse[1]);
        c.wheel(&mut cam, true, Some(mouse));
        let after = cam.screen_to_world(mouse[0], mouse[1]);
        assert!((before.0 - after.0).abs() < 1e-3 && (before.1 - after.1).abs() < 1e-3);
    }

    #[test]
    fn drag_moves_the_map_with_the_mouse_and_coasts() {
        let mut cam = Camera::new([1280.0, 720.0]);
        cam.zoom = 2.0;
        let mut c = CameraControls::default();
        c.start_drag([100.0, 100.0]);
        c.drag(&mut cam, [60.0, 100.0]);
        assert_eq!(cam.center, [20.0, 0.0]);
        c.stop_drag();
        c.update(&mut cam, 16.0, MoveKeys::default(), None, false);
        assert!(cam.center[0] > 20.0, "keeps coasting");
    }

    #[test]
    fn a_pinch_zooms_around_the_fingers_and_pans_with_them() {
        let mut cam = Camera::new([1280.0, 720.0]);
        cam.zoom = 1.0;
        let mut c = CameraControls::default();
        // Spreading two fingers to twice their distance around (300, 200)
        // doubles the zoom and keeps the point between them in place.
        let before = cam.screen_to_world(300.0, 200.0);
        c.start_pinch([[250.0, 200.0], [350.0, 200.0]]);
        assert!(c.currently_pinching && !c.currently_moving);
        c.pinch(&mut cam, [[200.0, 200.0], [400.0, 200.0]]);
        assert!((cam.zoom - 2.0).abs() < 1e-6);
        let after = cam.screen_to_world(300.0, 200.0);
        assert!((before.0 - after.0).abs() < 1e-3 && (before.1 - after.1).abs() < 1e-3);
        // Moving both fingers 40 px left pans 20 world px at zoom 2.
        let x = cam.center[0];
        c.pinch(&mut cam, [[160.0, 200.0], [360.0, 200.0]]);
        assert!((cam.center[0] - (x + 20.0)).abs() < 1e-3);
        // Pinching past the limits clamps, and lifting a finger ends it.
        c.pinch(&mut cam, [[359.0, 200.0], [360.0, 200.0]]);
        assert_eq!(cam.zoom, MIN_ZOOM);
        c.stop_drag();
        assert!(!c.currently_pinching);
        let z = cam.zoom;
        c.pinch(&mut cam, [[0.0, 0.0], [500.0, 0.0]]);
        assert_eq!(cam.zoom, z);
    }
}

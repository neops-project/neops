//! Which part of the web is on screen. The web lives in a square from 0 to 1;
//! the camera has a center in it and a zoom, and glides to where it is sent.

pub const MAX_ZOOM: f64 = 8.0;

#[derive(Debug, Clone, Copy)]
pub struct Camera {
    pub zoom: f64,
    pub x: f64,
    pub y: f64,
    /// Where it is going.
    target: (f64, f64, f64),
}

impl Default for Camera {
    fn default() -> Self {
        Camera {
            zoom: 1.0,
            x: 0.5,
            y: 0.5,
            target: (1.0, 0.5, 0.5),
        }
    }
}

impl Camera {
    /// From a place in the web to dots on a canvas of `size` dots.
    pub fn project(&self, at: (f64, f64), size: (f64, f64)) -> (f64, f64) {
        (
            (at.0 - self.x) * self.zoom * size.0 + size.0 / 2.0,
            (at.1 - self.y) * self.zoom * size.1 + size.1 / 2.0,
        )
    }

    /// From dots on the canvas to the place in the web under them.
    pub fn unproject(&self, dot: (f64, f64), size: (f64, f64)) -> (f64, f64) {
        (
            (dot.0 - size.0 / 2.0) / (self.zoom * size.0) + self.x,
            (dot.1 - size.1 / 2.0) / (self.zoom * size.1) + self.y,
        )
    }

    pub fn zoom_target(&self) -> f64 {
        self.target.0
    }

    pub fn is_reset(&self) -> bool {
        let (zoom, x, y) = self.target;
        zoom == 1.0 && x == 0.5 && y == 0.5
    }

    pub fn reset(&mut self) {
        self.target = (1.0, 0.5, 0.5);
    }

    /// Sets the target, without going far beyond the edges of the web.
    fn aim(&mut self, zoom: f64, x: f64, y: f64) {
        let zoom = zoom.clamp(1.0, MAX_ZOOM);
        // Half a view from the edge, and a little more to get at nodes that
        // are under the buttons or the overview.
        let edge = 0.3 / zoom;
        self.target = (zoom, x.clamp(edge, 1.0 - edge), y.clamp(edge, 1.0 - edge));
    }

    pub fn center_on(&mut self, at: (f64, f64), zoom: f64) {
        self.aim(zoom, at.0, at.1);
    }

    /// Zooms by `factor`, keeping what is under `dot` where it is.
    pub fn zoom_at(&mut self, factor: f64, dot: (f64, f64), size: (f64, f64)) {
        let (zoom, x, y) = self.target;
        let to = (zoom * factor).clamp(1.0, MAX_ZOOM);
        // Zoomed all the way out, the whole web is shown again.
        if to == 1.0 {
            self.reset();
            return;
        }
        let offset = (dot.0 / size.0 - 0.5, dot.1 / size.1 - 0.5);
        let under = (x + offset.0 / zoom, y + offset.1 / zoom);
        self.aim(to, under.0 - offset.0 / to, under.1 - offset.1 / to);
    }

    /// Moves the picture by a number of dots, at once.
    pub fn drag(&mut self, by: (f64, f64), size: (f64, f64)) {
        let (zoom, x, y) = self.target;
        self.aim(zoom, x - by.0 / (zoom * size.0), y - by.1 / (zoom * size.1));
        (self.zoom, self.x, self.y) = self.target;
    }

    /// Goes to a place if it is near the edge of the view or outside of it.
    pub fn keep_visible(&mut self, at: (f64, f64)) {
        let (zoom, x, y) = self.target;
        let reach = 0.38 / zoom;
        if (at.0 - x).abs() > reach || (at.1 - y).abs() > reach {
            self.aim(zoom, at.0, at.1);
        }
    }

    pub fn advance(&mut self, seconds: f64) {
        let step = 1.0 - (-seconds * 14.0).exp();
        let glide = |from: f64, to: f64| {
            if (to - from).abs() < 0.001 {
                to
            } else {
                from + (to - from) * step
            }
        };
        self.zoom = glide(self.zoom, self.target.0);
        self.x = glide(self.x, self.target.1);
        self.y = glide(self.y, self.target.2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (f64, f64) = (200.0, 100.0);

    fn settle(camera: &mut Camera) {
        for _ in 0..100 {
            camera.advance(0.1);
        }
    }

    #[test]
    fn shows_everything_at_first() {
        let camera = Camera::default();
        assert_eq!(camera.project((0.0, 0.0), SIZE), (0.0, 0.0));
        assert_eq!(camera.project((1.0, 1.0), SIZE), SIZE);
    }

    #[test]
    fn zooming_keeps_the_point_under_the_mouse() {
        let mut camera = Camera::default();
        let dot = (150.0, 20.0);
        let before = camera.unproject(dot, SIZE);
        camera.zoom_at(2.0, dot, SIZE);
        settle(&mut camera);
        let after = camera.unproject(dot, SIZE);
        assert_eq!(camera.zoom, 2.0);
        assert!((before.0 - after.0).abs() < 1e-9 && (before.1 - after.1).abs() < 1e-9);
        camera.zoom_at(0.1, dot, SIZE);
        assert!(camera.is_reset());
    }

    #[test]
    fn stays_near_the_web() {
        let mut camera = Camera::default();
        camera.center_on((0.0, 1.0), 4.0);
        settle(&mut camera);
        // The corner is on screen, with little room beyond it.
        let corner = camera.project((0.0, 1.0), SIZE);
        assert!(corner.0 > 0.0 && corner.0 < SIZE.0 / 4.0, "{corner:?}");
        assert!(
            corner.1 < SIZE.1 && corner.1 > SIZE.1 * 3.0 / 4.0,
            "{corner:?}"
        );
    }

    #[test]
    fn dragging_moves_the_picture_along() {
        let mut camera = Camera::default();
        camera.zoom_at(4.0, (100.0, 50.0), SIZE);
        settle(&mut camera);
        let before = camera.project((0.5, 0.5), SIZE);
        camera.drag((20.0, -8.0), SIZE);
        let after = camera.project((0.5, 0.5), SIZE);
        assert!((after.0 - before.0 - 20.0).abs() < 1e-9);
        assert!((after.1 - before.1 + 8.0).abs() < 1e-9);
    }
}

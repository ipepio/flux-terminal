//! Gestos de la barra integrada. Las coordenadas de pantalla de AppKit son
//! puntos (no píxeles de la superficie) y crecen hacia arriba.

use std::time::{Duration, Instant};

use objc2::MainThreadMarker;
use objc2_app_kit::{NSEvent, NSScreen};
use objc2_foundation::{NSPoint, NSRect};
use winit::window::Window;

const CLICK_SLOP: f64 = 4.0;
const DRAG_CHECK: Duration = Duration::from_millis(32);

#[derive(Default)]
pub(super) struct Titlebar {
    click: Option<(Instant, NSPoint)>,
    check_at: Option<Instant>,
}

impl Titlebar {
    pub(super) fn press(&mut self, window: &Window) {
        if window.fullscreen().is_some() {
            *self = Self::default();
            return;
        }
        let now = Instant::now();
        let point = NSEvent::mouseLocation();
        if self.double_click(now, point, NSEvent::doubleClickInterval()) {
            window.set_maximized(!window.is_maximized());
        } else if window.drag_window().is_ok() {
            // performWindowDragWithEvent: delega en WindowServer, vuelve de
            // inmediato y puede consumir el mouseUp. Solo vigilar este gesto.
            self.check_at = Some(now + DRAG_CHECK);
        }
    }

    fn double_click(&mut self, now: Instant, point: NSPoint, interval: f64) -> bool {
        self.check_at = None;
        if let Some((at, first)) = self.click.take()
            && now.duration_since(at).as_secs_f64() <= interval
            && nearby(first, point)
        {
            return true;
        }
        self.click = Some((now, point));
        false
    }

    pub(super) fn update(&mut self, window: &Window, now: Instant) -> Option<Instant> {
        let next = self.check_at?;
        if now < next {
            return Some(next);
        }
        let down = NSEvent::pressedMouseButtons() & 1 != 0;
        let point = NSEvent::mouseLocation();
        if self.sample(now, point, down)
            && window.fullscreen().is_none()
            && !window.is_maximized()
            && let Some(mtm) = MainThreadMarker::new()
            && NSScreen::screens(mtm)
                .iter()
                .any(|screen| at_top(point, screen.frame(), screen.visibleFrame()))
        {
            // Zoom nativo: conserva el espacio de trabajo, el menú y el Dock.
            window.set_maximized(true);
        }
        self.check_at
    }

    /// Devuelve true solo al soltar después de un desplazamiento efectivo.
    fn sample(&mut self, now: Instant, point: NSPoint, down: bool) -> bool {
        if self.click.is_some_and(|(_, first)| !nearby(first, point)) {
            self.click = None;
        }
        self.check_at = down.then_some(now + DRAG_CHECK);
        !down && self.click.is_none()
    }
}

fn nearby(a: NSPoint, b: NSPoint) -> bool {
    (a.x - b.x).abs() <= CLICK_SLOP && (a.y - b.y).abs() <= CLICK_SLOP
}

fn at_top(point: NSPoint, frame: NSRect, visible: NSRect) -> bool {
    let top = frame.origin.y + frame.size.height;
    let menu = visible.origin.y + visible.size.height;
    point.x >= frame.origin.x
        && point.x < frame.origin.x + frame.size.width
        && point.y <= top
        && point.y >= menu.min(top - CLICK_SLOP)
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_foundation::NSSize;

    #[test]
    fn doble_clic_solo_en_el_mismo_sitio_y_dentro_del_intervalo() {
        let mut bar = Titlebar::default();
        let t = Instant::now();
        let p = NSPoint::new(300., 200.);
        assert!(!bar.double_click(t, p, 0.4));
        assert!(!bar.sample(t, p, false));
        assert_eq!(bar.check_at, None);
        assert!(bar.double_click(t + Duration::from_millis(200), p, 0.4));
        assert!(!bar.double_click(t + Duration::from_millis(300), p, 0.4));
        assert!(!bar.double_click(t + Duration::from_millis(800), p, 0.4));
        assert!(!bar.double_click(
            t + Duration::from_millis(900),
            NSPoint::new(320., 200.),
            0.4
        ));
    }

    #[test]
    fn arrastrar_solo_ajusta_al_soltar_y_cancela_el_doble_clic() {
        let mut bar = Titlebar::default();
        let t = Instant::now();
        let start = NSPoint::new(150., 600.);
        let end = NSPoint::new(150., 900.);
        assert!(!bar.double_click(t, start, 0.5));
        assert!(!bar.sample(t, end, true));
        assert!(bar.check_at.is_some());
        assert!(bar.sample(t, end, false));
        assert_eq!(bar.check_at, None);
        assert!(!bar.double_click(t, start, 0.5));
    }

    #[test]
    fn borde_superior_en_pantalla_desplazada_con_y_sin_menu() {
        let origin = NSPoint::new(-1440., -200.);
        let frame = NSRect::new(origin, NSSize::new(1440., 900.));
        let visible = NSRect::new(origin, NSSize::new(1440., 875.));
        assert!(at_top(NSPoint::new(-500., 680.), frame, visible));
        assert!(!at_top(NSPoint::new(-500., 660.), frame, visible));
        assert!(!at_top(NSPoint::new(0., 700.), frame, visible));
        assert!(!at_top(NSPoint::new(-500., 701.), frame, visible));
        assert!(at_top(NSPoint::new(-500., 699.), frame, frame));
        assert!(!at_top(NSPoint::new(-500., 680.), frame, frame));
    }
}

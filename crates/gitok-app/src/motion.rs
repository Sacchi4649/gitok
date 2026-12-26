//! Gerak: satu set durasi, dan latar yang berubah halus saat ditunjuk, ditekan,
//! atau dipilih.
//!
//! Semuanya melambat di akhir dan langsung selesai bila sistem meminta gerak
//! dikurangi. Bila tujuannya berubah di tengah jalan, geraknya berlanjut dari
//! tempat terakhir. Tidak ada yang menunggu gerak selesai.

use std::time::Duration;

use gpui_kit::{
    App, Bounds, DispatchPhase, Element, ElementId, GlobalElementId, Hitbox, HitboxBehavior, Hsla,
    InspectorElementId, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, Position, Rgba, Style, Window,
    base::motion::{Interpolate, Transition, transition},
    component::ActiveTheme as _,
    fill, px,
};

use crate::theme::RING;

/// Tombol dan baris yang ditunjuk atau dilepas. Saat ditekan, responsnya
/// langsung.
const HOVER: Duration = Duration::from_millis(90);
/// Sorotan yang pindah ke repo, tab, atau file lain.
const SELECT: Duration = Duration::from_millis(130);

/// Latar yang mengisi elemen induknya, di belakang isinya. Pasang sebagai isi
/// pertama dari elemen [`ringed`](crate::components::ringed).
pub(crate) struct Glow {
    rest: Option<Hsla>,
    hover: Hsla,
    press: Hsla,
    is_selected: bool,
    radius: Pixels,
}

/// Warna selama bergerak. Dicampur sebagai RGB, supaya dari transparan ke abu
/// tidak melewati warna lain.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Paint(Rgba);

#[derive(Clone, Copy, Default, PartialEq)]
struct Touch {
    is_pressed: bool,
    was_selected: bool,
}

impl Glow {
    pub(crate) fn new(hover: Hsla, press: Hsla) -> Self {
        Self {
            rest: None,
            hover,
            press,
            is_selected: false,
            radius: px(6.),
        }
    }

    /// Latar tetap untuk pilihan aktif. Tidak berubah saat ditunjuk atau
    /// ditekan, supaya yang aktif selalu bisa dibedakan.
    pub(crate) fn selected(mut self, fill: Option<Hsla>) -> Self {
        self.is_selected = fill.is_some();
        self.rest = fill;
        self
    }

    pub(crate) fn radius(mut self, radius: Pixels) -> Self {
        self.radius = radius;
        self
    }

    fn target(&self, is_hovered: bool, is_pressed: bool) -> Paint {
        let color = match (self.rest, is_hovered) {
            (Some(rest), _) => rest,
            (None, true) if is_pressed => self.press,
            (None, true) => self.hover,
            // Memudar ke warna yang sama, bukan ke hitam.
            (None, false) => self.hover.opacity(0.),
        };
        Paint(color.into())
    }
}

impl Interpolate for Paint {
    fn interpolate(&self, target: &Self, progress: f32) -> Self {
        let mix = |from: f32, to: f32| from + (to - from) * progress;
        let (from, to) = (self.0, target.0);
        Self(Rgba {
            r: mix(from.r, to.r),
            g: mix(from.g, to.g),
            b: mix(from.b, to.b),
            a: mix(from.a, to.a),
        })
    }
}

impl Element for Glow {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        Some("glow".into())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style {
            position: Position::Absolute,
            ..Style::default()
        };
        let edge = (-RING).into();
        style.inset.top = edge;
        style.inset.right = edge;
        style.inset.bottom = edge;
        style.inset.left = edge;
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        _: &mut App,
    ) -> Hitbox {
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        hitbox: &mut Hitbox,
        window: &mut Window,
        cx: &mut App,
    ) {
        let touch = window.use_keyed_state("touch", cx, |_, _| Touch {
            is_pressed: false,
            was_selected: self.is_selected,
        });
        let Touch {
            is_pressed,
            was_selected,
        } = *touch.read(cx);
        let is_hovered = hitbox.is_hovered(window);
        let duration = if is_hovered && is_pressed {
            Duration::ZERO
        } else if was_selected != self.is_selected {
            SELECT
        } else {
            HOVER
        };
        if was_selected != self.is_selected {
            let is_selected = self.is_selected;
            // Tidak perlu digambar ulang: warnanya sudah menuju yang baru.
            touch.update(cx, |touch, _| touch.was_selected = is_selected);
        }
        let target = self.target(is_hovered, is_pressed);
        // Setiap tema punya geraknya sendiri. Saat tema berganti, warna lamanya
        // tidak boleh ikut memudar di atas tulisan yang sudah berganti warna.
        let id = if cx.theme().is_dark() {
            "dark"
        } else {
            "light"
        };
        let Paint(color) = transition(id, target, Transition::new(duration), window, cx);
        if color.a > 0. {
            window.paint_quad(fill(bounds, color).corner_radii(self.radius));
        }

        let view = window.current_view();
        let area = hitbox.clone();
        window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Capture && area.is_hovered(window) != is_hovered {
                cx.notify(view);
            }
        });
        let (area, state) = (hitbox.clone(), touch.clone());
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            // Tombol di dalam baris sudah mengambil penekanannya sendiri.
            let is_ours = phase == DispatchPhase::Bubble && !window.default_prevented();
            if is_ours && event.button == MouseButton::Left && area.is_hovered(window) {
                state.update(cx, |touch, _| touch.is_pressed = true);
                cx.notify(view);
            }
        });
        if is_pressed {
            window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    touch.update(cx, |touch, _| touch.is_pressed = false);
                    cx.notify(view);
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::rgb;

    fn color(hex: u32) -> Hsla {
        rgb(hex).into()
    }

    #[test]
    fn every_state_has_its_own_fill() {
        let (hover, press, chosen) = (color(0x222222), color(0x333333), color(0x444444));
        let plain = Glow::new(hover, press);
        let selected = Glow::new(hover, press).selected(Some(chosen));
        assert_eq!(plain.target(false, false).0.a, 0.);
        assert_eq!(plain.target(true, false), Paint(hover.into()));
        assert_eq!(plain.target(true, true), Paint(press.into()));
        // Ditekan lalu digeser keluar berarti batal.
        assert_eq!(plain.target(false, true).0.a, 0.);
        assert_eq!(selected.target(false, false), Paint(chosen.into()));
        assert_eq!(selected.target(true, false), Paint(chosen.into()));
        assert_eq!(selected.target(true, true), Paint(chosen.into()));
    }

    #[test]
    fn a_fading_fill_keeps_its_color() {
        let gray = Glow::new(color(0x808080), color(0x808080));
        let half = gray
            .target(false, false)
            .interpolate(&gray.target(true, false), 0.5);
        assert!((half.0.a - 0.5).abs() < 0.01, "{half:?}");
        assert!((half.0.r - 0.5).abs() < 0.01, "{half:?}");
    }
}

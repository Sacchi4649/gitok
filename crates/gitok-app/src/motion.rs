//! Gerak: satu set durasi, latar yang berubah halus saat ditunjuk, ditekan, atau
//! dipilih, dan isi yang baru datang.
//!
//! Semuanya melambat di akhir dan langsung selesai bila sistem meminta gerak
//! dikurangi. Bila tujuannya berubah di tengah jalan, geraknya berlanjut dari
//! tempat terakhir. Tidak ada yang menunggu gerak selesai.

use std::time::{Duration, Instant};

use gpui_kit::{
    AnyElement, App, Bounds, DispatchPhase, Element, ElementId, EntityId, Global, GlobalElementId,
    Hitbox, HitboxBehavior, Hsla, InspectorElementId, IntoElement, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, Position, RenderOnce,
    Rgba, Style, Styled as _, Window,
    base::{
        self, ReduceMotionPreference,
        motion::{Interpolate, Transition, transition},
    },
    component::ActiveTheme as _,
    div, fill, px,
};

use crate::theme::RING;

/// Tombol dan baris yang ditunjuk atau dilepas. Saat ditekan, responsnya
/// langsung.
const HOVER: Duration = Duration::from_millis(90);
/// Sorotan yang pindah ke repo, tab, atau file lain.
const SELECT: Duration = Duration::from_millis(130);
/// Isi yang baru selesai dibaca.
const APPEAR: Duration = Duration::from_millis(120);
/// Hasil yang menggantikan keterangan prosesnya.
const RESULT: Duration = Duration::from_millis(140);
/// Sorotan pada yang baru saja berpindah.
const FLASH: Duration = Duration::from_millis(180);

/// Selalu kurangi gerak, atau ikuti preferensi sistem.
pub(crate) fn reduce(always: bool, cx: &mut App) {
    let preference = if always {
        ReduceMotionPreference::Reduce
    } else {
        ReduceMotionPreference::System
    };
    base::set_reduce_motion_preference(preference, cx);
}

/// Baca ulang preferensi sistem, yang bisa berubah selagi Gitok terbuka. Pilihan
/// pengguna di Gitok tetap didahulukan.
pub(crate) fn follow_system(cx: &mut App) {
    base::apply_system_reduce_motion(cx);
}

/// Awal sebuah gerak yang hanya terjadi sekali. Disimpan bersama datanya, jadi
/// menggambar ulang, mengubah ukuran, atau menggulir tidak mengulanginya.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Since(Instant);

impl Since {
    pub(crate) fn now(cx: &App) -> Self {
        Self(cx.background_executor().now())
    }

    #[cfg(test)]
    pub(crate) fn for_test() -> Self {
        Self(Instant::now())
    }

    /// Dari 0 ke 1. Minta digambar lagi selama belum selesai.
    fn progress(self, length: Duration, window: &Window, cx: &App) -> f32 {
        if cx.reduce_motion() {
            return 1.;
        }
        let elapsed = cx.background_executor().now().duration_since(self.0);
        let progress = eased(elapsed, length);
        if progress < 1. {
            window.request_animation_frame();
        }
        progress
    }
}

/// Cepat di awal, melambat di akhir.
fn eased(elapsed: Duration, length: Duration) -> f32 {
    let left = 1. - (elapsed.as_secs_f32() / length.as_secs_f32()).min(1.);
    1. - left.powi(3)
}

/// Isi yang muncul sekali, sejak datanya siap.
#[derive(IntoElement)]
pub(crate) struct Appear {
    since: Since,
    length: Duration,
    content: AnyElement,
}

impl Appear {
    pub(crate) fn new(since: Since, content: impl IntoElement) -> Self {
        Self {
            since,
            length: APPEAR,
            content: content.into_any_element(),
        }
    }

    /// Untuk hasil sebuah tindakan, sejak tindakannya selesai.
    pub(crate) fn result(since: Since, content: impl IntoElement) -> Self {
        Self {
            length: RESULT,
            ..Self::new(since, content)
        }
    }
}

impl RenderOnce for Appear {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        div()
            .size_full()
            .opacity(self.since.progress(self.length, window, cx))
            .child(self.content)
    }
}

/// Sorotan singkat di belakang isi elemen yang `relative`.
#[derive(IntoElement)]
pub(crate) struct Flash {
    since: Since,
    inset: Pixels,
    radius: Pixels,
}

impl Flash {
    pub(crate) fn new(since: Since, inset: Pixels, radius: Pixels) -> Self {
        Self {
            since,
            inset,
            radius,
        }
    }
}

impl RenderOnce for Flash {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        const STRONGEST: f32 = 0.35;
        let left = 1. - self.since.progress(FLASH, window, cx);
        div()
            .absolute()
            .inset(self.inset)
            .rounded(self.radius)
            .bg(cx.theme().info.opacity(STRONGEST * left))
    }
}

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
    /// Sorotannya baru pindah ke tempat lain dan masih memudar.
    is_leaving: bool,
}

/// Yang terakhir ditinggalkan sorotan. Saat pilihan berpindah cepat, hanya yang
/// ini masih memudar. Yang lebih lama langsung selesai, supaya tidak ada ekor.
struct LastLeft(EntityId);

impl Global for LastLeft {}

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
            is_leaving: false,
        });
        let Touch {
            is_pressed,
            was_selected,
            is_leaving,
        } = *touch.read(cx);
        let is_hovered = hitbox.is_hovered(window);
        let is_overtaken = is_leaving
            && cx
                .try_global::<LastLeft>()
                .is_some_and(|last| last.0 != touch.entity_id());
        let duration = if is_overtaken || is_hovered && is_pressed {
            Duration::ZERO
        } else if was_selected != self.is_selected {
            SELECT
        } else {
            HOVER
        };
        // Di bawah ini tidak perlu digambar ulang: warnanya sudah menuju yang
        // baru.
        if was_selected != self.is_selected {
            let is_selected = self.is_selected;
            touch.update(cx, |touch, _| {
                touch.was_selected = is_selected;
                touch.is_leaving = !is_selected;
            });
            if !is_selected {
                cx.set_global(LastLeft(touch.entity_id()));
            }
        } else if is_overtaken {
            touch.update(cx, |touch, _| touch.is_leaving = false);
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
    fn a_single_motion_slows_down_and_ends() {
        let at = |millis| eased(Duration::from_millis(millis), APPEAR);
        assert_eq!(at(0), 0.);
        let steps = [at(30) - at(0), at(60) - at(30), at(90) - at(60)];
        assert!(steps[0] > steps[1] && steps[1] > steps[2], "{steps:?}");
        assert_eq!(at(120), 1.);
        assert_eq!(at(5000), 1.);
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

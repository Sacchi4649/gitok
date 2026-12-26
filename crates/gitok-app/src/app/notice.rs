//! Kabar di bawah judul halaman: yang gagal, atau hasil Auto Commit. Hanya satu
//! pada satu waktu, dan hilang begitu pengguna melakukan hal lain.

use std::path::PathBuf;

use gpui_kit::{
    AnyElement, Context, IntoElement as _, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _,
    assets::IconName,
    component::{ActiveTheme as _, Icon, Sizable as _, h_flex},
    px,
};

use super::Gitok;
use crate::components::{button, message_with};

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Kind {
    Problem,
    /// Agent tidak memberi pesan untuk Auto Commit di repo ini. Pengguna yang
    /// memilih kelanjutannya.
    NoMessage(PathBuf),
    Done,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Notice {
    pub(super) kind: Kind,
    pub(super) text: SharedString,
}

impl From<String> for Notice {
    fn from(problem: String) -> Self {
        Self {
            kind: Kind::Problem,
            text: problem.into(),
        }
    }
}

impl Gitok {
    pub(super) fn render_notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Notice { kind, text } = self.notice.clone()?;
        let (id, icon, color) = match kind {
            Kind::Done => ("done", IconName::Check, cx.theme().success),
            Kind::Problem | Kind::NoMessage(_) => {
                ("error", IconName::CircleAlert, cx.theme().danger)
            }
        };
        let choices = match kind {
            Kind::NoMessage(repo) => Some(render_choices(repo, cx)),
            Kind::Problem | Kind::Done => None,
        };
        Some(message_with(
            id,
            Icon::new(icon).xsmall(),
            text,
            color,
            choices,
            cx,
        ))
    }
}

/// Agent gagal menulis pesan untuk `repo`: ulangi, atau tanpa AI.
fn render_choices(repo: PathBuf, cx: &mut Context<Gitok>) -> AnyElement {
    let again = repo.clone();
    // Bergaris tepi, karena latar kotak pesannya sewarna dengan tombol.
    let line = cx.theme().border;
    let again = button("try-again", "Try again", true, cx)
        .border_color(line)
        .on_click(cx.listener(move |this, _, window, cx| {
            let agent = this.settings.agent();
            this.auto_commit(again.clone(), agent, window, cx);
        }));
    let without = button("without-ai", "Use a message without AI", true, cx)
        .border_color(line)
        .on_click(cx.listener(move |this, _, window, cx| {
            this.auto_commit(repo.clone(), None, window, cx);
        }));
    h_flex()
        .flex_none()
        .gap(px(6.))
        .child(again)
        .child(without)
        .into_any_element()
}

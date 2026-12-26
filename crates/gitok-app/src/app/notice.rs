//! Kabar untuk pengguna. Yang gagal tampil di bawah judul halaman. Yang berhasil
//! menggantikan keterangan prosesnya, di tempat yang sama.

use std::path::{Path, PathBuf};

use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement as _, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _,
    assets::IconName,
    component::{ActiveTheme as _, Icon, Sizable as _, h_flex},
    div, px,
};

use super::Gitok;
use crate::{
    components::{button, hint, icon_button, message_with, outlined},
    motion::{Appear, Since},
};

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Kind {
    Problem,
    /// Agent tidak memberi pesan untuk Auto Commit di repo ini. Pengguna yang
    /// memilih kelanjutannya.
    NoMessage(PathBuf),
}

/// Yang gagal. Hanya satu pada satu waktu, dan hilang begitu pengguna melakukan
/// hal lain.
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

/// Push All yang berhenti karena sebuah repo gagal dikirim. Berbeda dari
/// [`Notice`], ini tetap tampil di semua halaman sampai pengguna menutupnya,
/// mengulangi Push All, atau berhasil mengirim repo itu.
#[derive(Clone, Debug)]
pub(super) struct PushFailure {
    pub(super) repo: PathBuf,
    pub(super) text: SharedString,
}

/// Tempat keterangan proses yang digantikan oleh hasilnya.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    /// Kiri bawah halaman.
    Footer,
    /// Tombol Push All di sidebar.
    PushAll,
}

/// Yang baru saja berhasil. Hilang bersama [`Notice`], atau saat pengguna
/// meninggalkan jendelanya setelah melihatnya.
#[derive(Clone, Debug)]
pub(super) struct Done {
    pub(super) place: Place,
    pub(super) text: SharedString,
    since: Since,
}

impl Done {
    pub(super) fn new(place: Place, text: impl Into<SharedString>, cx: &App) -> Self {
        Self {
            place,
            text: text.into(),
            since: Since::now(cx),
        }
    }
}

impl Gitok {
    /// Dipanggil saat pengguna melakukan hal lain.
    pub(super) fn clear_news(&mut self) {
        self.notice = None;
        self.done = None;
    }

    pub(super) fn render_notices(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let failure = self.push_failure.as_ref();
        let failure = failure.map(|failure| self.render_push_failure(failure, cx));
        failure.into_iter().chain(self.render_notice(cx)).collect()
    }

    fn render_notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Notice { kind, text } = self.notice.clone()?;
        let choices = match kind {
            Kind::NoMessage(repo) => Some(render_choices(repo, cx)),
            Kind::Problem => None,
        };
        Some(problem("error", text, choices, cx))
    }

    fn render_push_failure(&self, failure: &PushFailure, cx: &mut Context<Self>) -> AnyElement {
        let repo = &failure.repo;
        let is_elsewhere = self.navigation.repo() != Some(repo) || self.preferences.is_some();
        let can_show = is_elsewhere && self.finds(repo);
        let show = can_show.then(|| {
            let repo = repo.clone();
            let label = format!("Show {}", self.repo_name(&repo));
            outlined(button("show-failed", label, true, cx), cx).on_click(cx.listener(
                move |this, _, window, cx| {
                    this.select(repo.clone(), window, cx);
                },
            ))
        });
        let targets = self.push_all_targets();
        let again = (!targets.is_empty()).then(|| {
            let blocked = self.push_all_refusal(&targets);
            let again = button("push-again", "Push all again", blocked.is_none(), cx);
            let again = outlined(again, cx);
            match blocked {
                None => {
                    again.on_click(cx.listener(|this, _, window, cx| this.push_all(window, cx)))
                }
                Some((repo, reason)) => hint(again, format!("{}: {reason}", self.repo_name(repo))),
            }
        });
        let close = icon_button("close-failure", IconName::X, "Close", cx).on_click(cx.listener(
            |this, _, _, cx| {
                this.push_failure = None;
                cx.notify();
            },
        ));
        let choices = h_flex()
            .flex_none()
            .gap(px(6.))
            .children(show)
            .children(again)
            .child(close);
        problem(
            "push-failure",
            failure.text.clone(),
            Some(choices.into_any_element()),
            cx,
        )
    }

    fn finds(&self, repo: &Path) -> bool {
        let workspace = self.project.workspace();
        workspace.is_some_and(|workspace| workspace.find(repo).is_some())
    }

    /// Hasil yang tampil di `place`, bila ada.
    pub(super) fn render_done(&self, place: Place, cx: &App) -> Option<AnyElement> {
        let done = self.done.as_ref().filter(|done| done.place == place)?;
        let text = &done.text;
        let line = match text.split_once('\n') {
            Some((first, _)) => format!("{first}..."),
            None => text.to_string(),
        };
        let line = h_flex()
            .id("done")
            .role(Role::Status)
            .aria_label(text.clone())
            .gap_2()
            .child(
                Icon::new(IconName::Check)
                    .xsmall()
                    .flex_none()
                    .text_color(cx.theme().success),
            )
            .child(div().min_w_0().truncate().child(line));
        Some(Appear::result(done.since, hint(line, text.clone())).into_any_element())
    }
}

fn problem(
    id: &'static str,
    text: SharedString,
    choices: Option<AnyElement>,
    cx: &App,
) -> AnyElement {
    let icon = Icon::new(IconName::CircleAlert).xsmall();
    message_with(id, icon, text, cx.theme().danger, choices, cx)
}

/// Agent gagal menulis pesan untuk `repo`: ulangi, atau tanpa AI.
fn render_choices(repo: PathBuf, cx: &mut Context<Gitok>) -> AnyElement {
    let again = repo.clone();
    // Bergaris tepi, karena latar kotak pesannya sewarna dengan tombol.
    let again = outlined(button("try-again", "Try again", true, cx), cx).on_click(cx.listener(
        move |this, _, window, cx| {
            let agent = this.settings.agent();
            this.auto_commit(again.clone(), agent, window, cx);
        },
    ));
    let without = outlined(
        button("without-ai", "Use a message without AI", true, cx),
        cx,
    )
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

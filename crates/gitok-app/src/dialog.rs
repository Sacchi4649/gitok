//! Persetujuan sebelum tindakan yang tidak bisa dibatalkan.

use std::{cell::Cell, path::PathBuf, rc::Rc};

use gpui_kit::{
    Context, Window,
    component::{WindowExt as _, button::ButtonVariant},
};

use crate::{app::Gitok, operations::Action};

pub(crate) struct Question {
    pub(crate) title: String,
    pub(crate) description: String,
    /// Tulisan di tombol yang menjalankannya.
    pub(crate) button: &'static str,
}

impl Gitok {
    /// Jalankan `action` di `repo` hanya bila pengguna menyetujuinya.
    pub(crate) fn confirm(
        &self,
        question: Question,
        repo: PathBuf,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let owner = cx.entity().downgrade();
        // Dialog digambar berkali-kali, tetapi tindakannya hanya sekali.
        let action = Rc::new(Cell::new(Some(action)));
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (owner, repo, action) = (owner.clone(), repo.clone(), action.clone());
            alert
                .title(question.title.clone())
                .description(question.description.clone())
                .confirm()
                .ok_text(question.button)
                .ok_variant(ButtonVariant::Danger)
                .centered()
                .on_ok(move |_, window, cx| {
                    if let Some(action) = action.take() {
                        let _ = owner.update(cx, |this, cx| {
                            this.act(repo.clone(), action, window, cx);
                        });
                    }
                    true
                })
        });
    }
}

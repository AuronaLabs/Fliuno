use super::{Language, LanguageText};
use crate::updates::{self, Status};
use std::sync::mpsc::{self, Receiver, TryRecvError};

enum State {
    Checking(Receiver<Result<Status, String>>),
    Ready(Status),
    Failed,
}

pub(super) struct Panel {
    pub(super) return_to_draft: bool,
    state: State,
    browser_failed: bool,
}

impl Panel {
    pub(super) fn start(return_to_draft: bool) -> Self {
        let (sender, receiver) = mpsc::channel();
        let started = std::thread::Builder::new()
            .name("fliuno-update-check".into())
            .spawn(move || {
                let _ = sender.send(updates::check());
            });
        Self {
            return_to_draft,
            state: if started.is_ok() {
                State::Checking(receiver)
            } else {
                State::Failed
            },
            browser_failed: false,
        }
    }

    pub(super) fn poll(&mut self) -> bool {
        let State::Checking(receiver) = &self.state else {
            return false;
        };
        self.state = match receiver.try_recv() {
            Ok(Ok(status)) => State::Ready(status),
            Err(TryRecvError::Empty) => return false,
            Ok(Err(_)) | Err(TryRecvError::Disconnected) => State::Failed,
        };
        true
    }

    pub(super) fn open_page(&mut self) {
        if let State::Ready(status) = &self.state {
            self.browser_failed = updates::open_page(status).is_err();
        }
    }

    pub(super) fn actions(&self, lang: Language) -> &'static str {
        if matches!(self.state, State::Ready(_)) {
            lang.text(
                "Enter Open release page · Esc Back",
                "Enter 打开发布页 · Esc 返回",
            )
        } else {
            lang.text("Esc Back", "Esc 返回")
        }
    }

    pub(super) fn text(&self, lang: Language) -> String {
        let current = lang.text("Current version", "当前版本");
        let mut text = format!("{current}: {}\n\n", updates::CURRENT);
        match &self.state {
            State::Checking(_) => text.push_str(lang.text(
                "Checking GitHub for the latest stable release…", "正在向 GitHub 查询最新稳定版…",
            )),
            State::Failed => text.push_str(lang.text(
                "Update check failed. Check your network or proxy, or run fliuno --check-update for details.",
                "暂时查不到更新。请检查网络或代理，也可运行 fliuno --check-update 查看详情。",
            )),
            State::Ready(status) => {
                let heading = if status.newer {
                    lang.text("Update available", "有新版本")
                } else {
                    lang.text("No newer stable version; latest", "无需更新，最新稳定版")
                };
                text.push_str(&format!("{heading}: {}\n{}", status.latest, status.page()));
                if let Some(asset) = status.recommended_asset() {
                    let package = lang.text("Suggested installer", "安装版可下载");
                    text.push_str(&format!("\n{package}: {asset}"));
                }
                if self.browser_failed {
                    text.push('\n');
                    text.push_str(lang.text("Copy the address to your browser.", "请将上面的地址复制到浏览器。"));
                }
            }
        }
        text
    }
}

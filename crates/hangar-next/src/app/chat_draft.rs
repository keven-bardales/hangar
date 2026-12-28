//! What he left unsent in a conversation's box: the words, the files and pictures he attached
//! and the long text he pasted. It is written to the state folder whenever it changes, and
//! comes back when the conversation opens again, after a restart, a crash or in another
//! window, until he sends it or clears it.

use super::chat::{ChatSession, Pasted};
use super::{App, write_later};
use iced::widget::text_editor;
use std::path::{Path, PathBuf};

/// The unsent box as it is kept on disk.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Draft {
    #[serde(default)]
    pub text: String,
    /// Copies of the attached files under the state folder, which outlive the window.
    #[serde(default)]
    pub files: Vec<PathBuf>,
    /// Long text pasted as chips, whole.
    #[serde(default)]
    pub pasted: Vec<String>,
}

impl Draft {
    fn of(chat: &ChatSession) -> Draft {
        let mut text = chat.draft.text();
        // The editor ends its text with a newline of its own.
        if text.ends_with('\n') {
            text.pop();
        }
        Draft {
            text,
            files: chat.staged.clone(),
            pasted: chat.pasted.iter().map(|p| p.text.as_str().to_string()).collect(),
        }
    }

    fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.files.is_empty() && self.pasted.is_empty()
    }
}

fn file(state: &Path, session: &str) -> PathBuf {
    state.join("hangar-next").join("chat-draft").join(format!("{session}.json"))
}

/// The draft kept for `session`, without the files that no longer exist.
fn read(state: &Path, session: &str) -> Option<Draft> {
    let text = std::fs::read_to_string(file(state, session)).ok()?;
    let mut draft: Draft = serde_json::from_str(&text).ok()?;
    draft.files.retain(|f| f.exists());
    (!draft.is_empty()).then_some(draft)
}

impl App {
    /// Puts back what `id`'s box held when it was last left, once per window: a box he
    /// already typed in keeps what it has.
    pub(super) fn restore_draft(&mut self, id: &str) {
        let state = hangar_core::config::roots(self.profile.as_deref()).state;
        let chat = self.chats.entry(id.to_string()).or_default();
        if chat.draft_restored {
            return;
        }
        chat.draft_restored = true;
        let Some(kept) = read(&state, id) else { return };
        if !Draft::of(chat).is_empty() {
            return;
        }
        chat.draft = text_editor::Content::with_text(&kept.text);
        chat.draft.perform(text_editor::Action::Move(text_editor::Motion::DocumentEnd));
        chat.staged = kept.files.clone();
        chat.pasted = kept
            .pasted
            .iter()
            .map(|text| Pasted {
                label: hangar_chat::pasted::label(text),
                text: std::sync::Arc::new(text.clone()),
            })
            .collect();
        chat.draft_saved = Some(kept);
    }

    /// Writes every box whose contents changed since it was last written; an empty box takes
    /// its file away.
    pub(super) fn keep_drafts(&mut self) {
        let state = hangar_core::config::roots(self.profile.as_deref()).state;
        for (id, chat) in &mut self.chats {
            // A box not restored yet would overwrite the kept draft with its emptiness.
            if !chat.draft_restored {
                continue;
            }
            let now = Draft::of(chat);
            let before = chat.draft_saved.as_ref().cloned().unwrap_or_default();
            if now == before {
                continue;
            }
            chat.draft_saved = Some(now.clone());
            let path = file(&state, id);
            write_later(move || {
                if now.is_empty() {
                    let _ = std::fs::remove_file(&path);
                    return;
                }
                let Ok(text) = serde_json::to_string(&now) else { return };
                if let Some(dir) = path.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                if let Err(e) = std::fs::write(&path, text) {
                    eprintln!("hangar-next: could not keep the unsent message: {e}");
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_draft_drops_the_files_that_are_gone_and_an_empty_one_is_none() {
        let dir = std::env::temp_dir().join(format!("hangar-draft-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let kept_file = dir.join("doc.pdf");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&kept_file, "pdf").unwrap();
        let draft = Draft {
            text: "hola".into(),
            files: vec![kept_file.clone(), dir.join("gone.png")],
            pasted: vec!["{}".into()],
        };
        let path = file(&dir, "s1");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, serde_json::to_string(&draft).unwrap()).unwrap();
        let read_back = read(&dir, "s1").expect("kept");
        assert_eq!(read_back.files, vec![kept_file], "a deleted copy is left out");
        assert_eq!((read_back.text.as_str(), read_back.pasted.len()), ("hola", 1));
        std::fs::write(&path, serde_json::to_string(&Draft::default()).unwrap()).unwrap();
        assert!(read(&dir, "s1").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

//! IME: preedit/commit/disabled llegan por una única ruta; el commit se
//! enruta al propietario de entrada vigente y nunca cae a la PTY con un
//! modal/cajón capturando el teclado.

use winit::event::Ime;

use super::InputOwner;
use crate::app::App;
use crate::input;

#[cfg(feature = "agent-ui")]
use crate::composer;

impl<D: winit::raw_window_handle::HasDisplayHandle> App<D> {
    pub(super) fn on_ime(&mut self, ime: Ime) {
        match ime {
            Ime::Preedit(text, _) => self.input.set_ime_preedit(!text.is_empty()),
            Ime::Disabled => self.input.set_ime_preedit(false),
            Ime::Commit(text) => {
                self.input.set_ime_preedit(false);
                if self.view.focused() {
                    self.commit_ime(&text);
                }
            }
            Ime::Enabled => {}
        }
    }

    fn commit_ime(&mut self, text: &str) {
        let filtered = || {
            text.chars()
                .filter(|ch| !ch.is_control())
                .collect::<String>()
        };
        match self.input_state().owner() {
            InputOwner::Settings => {
                if self.settings.push_ime(&filtered()) {
                    self.request_redraw();
                }
            }
            InputOwner::Composer =>
            {
                #[cfg(feature = "agent-ui")]
                if self.composer.phase() == composer::Phase::Draft {
                    let text = filtered();
                    if !text.is_empty() && self.composer.draft_mut().insert_str(&text) {
                        self.request_redraw();
                    }
                }
            }
            InputOwner::Palette => {
                if self.palette.push_str(text) {
                    self.request_redraw();
                }
            }
            InputOwner::Blocks => {}
            InputOwner::Rename => {
                self.append_rename_text(text);
                self.request_redraw();
            }
            InputOwner::Search => {
                if self.search.push_str(&filtered()) {
                    self.update_search(None);
                }
            }
            InputOwner::Drawer => {
                if self.drawer.filter_active() && self.drawer.filter_push(text) {
                    self.request_redraw();
                }
            }
            InputOwner::Terminal => {
                if let Some(sid) = self.focused_input()
                    && let Some(proc) = self.tabs.session(sid)
                    && let Some(bytes) = input::ime_commit_bytes(text)
                {
                    let _ = proc.handle.write_input(&bytes);
                }
            }
        }
    }
}

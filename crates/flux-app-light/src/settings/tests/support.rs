use winit::event::ElementState;
use winit::keyboard::{Key, ModifiersState};

use crate::renderer::CellMetrics;
use crate::settings::{SettingsKeyOutcome, SettingsState};

pub(super) fn metrics() -> CellMetrics {
    CellMetrics {
        cell_width: 8.0,
        cell_height: 16.0,
    }
}

pub(super) fn press(
    state: &mut SettingsState,
    key: Key,
    modifiers: ModifiersState,
) -> SettingsKeyOutcome {
    let base = key.clone();
    state.handle_key(&key, &base, ElementState::Pressed, false, modifiers)
}

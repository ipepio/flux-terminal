//! Propietario de la entrada: una decisión pura sobre qué capa recibe cada
//! evento. Los modales (Ajustes, compositor `agent-ui`, paleta, bloques),
//! el renombrado, la búsqueda y el cajón enfocado se resuelven aquí sin
//! tocar ventanas ni PTYs, para poder probar la prioridad con estados
//! sintéticos.

/// Estado de los capturadores de entrada de la UI en un instante dado.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct InputState {
    pub settings: bool,
    pub composer: bool,
    pub palette: bool,
    pub blocks: bool,
    pub renaming: bool,
    pub search: bool,
    pub drawer_focused: bool,
}

/// Capa que posee la entrada. Los dos últimos valores son el terminal y su
/// cajón enfocado: en ambos siguen activos los atajos globales legítimos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InputOwner {
    Settings,
    Composer,
    Palette,
    Blocks,
    Rename,
    Search,
    Drawer,
    Terminal,
}

impl InputState {
    /// Prioridad de captura: modales/overlays y barras de edición primero;
    /// después el foco del cajón y, si no, el terminal.
    pub(crate) fn owner(self) -> InputOwner {
        if self.settings {
            InputOwner::Settings
        } else if self.composer {
            InputOwner::Composer
        } else if self.palette {
            InputOwner::Palette
        } else if self.blocks {
            InputOwner::Blocks
        } else if self.renaming {
            InputOwner::Rename
        } else if self.search {
            InputOwner::Search
        } else if self.drawer_focused {
            InputOwner::Drawer
        } else {
            InputOwner::Terminal
        }
    }
}

impl InputOwner {
    /// Los atajos globales (gestos fijos y atajos configurados) solo se
    /// ejecutan cuando no hay un capturador modal activo. El cajón enfocado
    /// no los bloquea: solo intercepta la entrada cruda.
    pub(crate) fn accepts_global_shortcuts(self) -> bool {
        matches!(self, InputOwner::Drawer | InputOwner::Terminal)
    }

    /// Solo el terminal sin capturadores ni cajón enfocado recibe teclas
    /// crudas, IME y pegados.
    pub(crate) fn accepts_terminal_input(self) -> bool {
        matches!(self, InputOwner::Terminal)
    }

    /// Los modales/overlays bloquean por completo el puntero subyacente
    /// (movimiento, rueda, botones y pegado) para que nada llegue a la PTY.
    /// Renombrar y buscar conservan su tratamiento geométrico propio.
    pub(crate) fn blocks_pointer_modal(self) -> bool {
        matches!(
            self,
            InputOwner::Settings | InputOwner::Composer | InputOwner::Palette | InputOwner::Blocks
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prioridad_de_propietarios_sin_capturadores_es_terminal() {
        let terminal = InputState::default();
        assert_eq!(terminal.owner(), InputOwner::Terminal);
        assert!(terminal.owner().accepts_global_shortcuts());
        assert!(terminal.owner().accepts_terminal_input());
        assert!(!terminal.owner().blocks_pointer_modal());

        assert_eq!(
            InputState {
                drawer_focused: true,
                ..InputState::default()
            }
            .owner(),
            InputOwner::Drawer
        );
    }

    #[test]
    fn compositor_abierto_posee_entrada_y_bloquea_pty_y_atajos() {
        let state = InputState {
            composer: true,
            ..InputState::default()
        };
        let owner = state.owner();
        assert_eq!(owner, InputOwner::Composer);
        assert!(!owner.accepts_terminal_input());
        assert!(!owner.accepts_global_shortcuts());
        assert!(owner.blocks_pointer_modal());

        // Aunque el cajón esté enfocado, el compositor modal manda.
        let both = InputState {
            composer: true,
            drawer_focused: true,
            ..InputState::default()
        };
        assert_eq!(both.owner(), InputOwner::Composer);
        assert!(!both.owner().accepts_terminal_input());
    }

    #[test]
    fn modales_y_barras_prevalecen_en_orden_y_bloquean_lo_subyacente() {
        let all = InputState {
            settings: true,
            composer: true,
            palette: true,
            blocks: true,
            renaming: true,
            search: true,
            drawer_focused: true,
        };
        assert_eq!(all.owner(), InputOwner::Settings);
        let no_settings = InputState {
            settings: false,
            ..all
        };
        assert_eq!(no_settings.owner(), InputOwner::Composer);
        let no_composer = InputState {
            composer: false,
            ..no_settings
        };
        assert_eq!(no_composer.owner(), InputOwner::Palette);
        let no_palette = InputState {
            palette: false,
            ..no_composer
        };
        assert_eq!(no_palette.owner(), InputOwner::Blocks);
        let no_blocks = InputState {
            blocks: false,
            ..no_palette
        };
        assert_eq!(no_blocks.owner(), InputOwner::Rename);
        let no_rename = InputState {
            renaming: false,
            ..no_blocks
        };
        assert_eq!(no_rename.owner(), InputOwner::Search);
        let no_search = InputState {
            search: false,
            ..no_rename
        };
        assert_eq!(no_search.owner(), InputOwner::Drawer);

        for owner in [
            InputOwner::Settings,
            InputOwner::Composer,
            InputOwner::Palette,
            InputOwner::Blocks,
            InputOwner::Rename,
            InputOwner::Search,
        ] {
            assert!(!owner.accepts_terminal_input(), "{owner:?}");
            assert!(!owner.accepts_global_shortcuts(), "{owner:?}");
        }
        for owner in [
            InputOwner::Settings,
            InputOwner::Composer,
            InputOwner::Palette,
            InputOwner::Blocks,
        ] {
            assert!(owner.blocks_pointer_modal(), "{owner:?}");
        }
        for owner in [InputOwner::Rename, InputOwner::Search] {
            assert!(!owner.blocks_pointer_modal(), "{owner:?}");
        }
    }

    #[test]
    fn cajon_enfocado_no_bloquea_atajos_globales_pero_si_entrada_cruda() {
        let state = InputState {
            drawer_focused: true,
            ..InputState::default()
        };
        let owner = state.owner();
        assert_eq!(owner, InputOwner::Drawer);
        assert!(owner.accepts_global_shortcuts());
        assert!(!owner.accepts_terminal_input());
        assert!(!owner.blocks_pointer_modal());
    }
}

//! Pila de pestañas cerradas (Ctrl+Shift+T): como Surf, 96 como mucho, solo en memoria, la más reciente arriba.
//! Guarda la posición original para que la pestaña vuelva a su sitio.
use std::collections::VecDeque;

use crate::state::SavedTab;

pub const CAPACITY: usize = 96;

pub struct ClosedTab {
    pub tab: SavedTab,
    /// Posición que tenía en la lista de pestañas.
    pub index: usize,
    pub favicon: Option<egui::TextureHandle>,
}

#[derive(Default)]
pub struct ClosedStack {
    v: VecDeque<ClosedTab>,
}

impl ClosedStack {
    pub fn push(&mut self, tab: SavedTab, index: usize, favicon: Option<egui::TextureHandle>) {
        if self.v.len() >= CAPACITY {
            self.v.pop_front();
        }
        self.v.push_back(ClosedTab { tab, index, favicon });
    }

    pub fn pop(&mut self) -> Option<ClosedTab> {
        self.v.pop_back()
    }

    /// Quita las que no cumplan `keep` (p. ej. las notas borradas).
    pub fn retain(&mut self, mut keep: impl FnMut(&SavedTab) -> bool) {
        self.v.retain(|c| keep(&c.tab));
    }

    pub fn len(&self) -> usize {
        self.v.len()
    }
}

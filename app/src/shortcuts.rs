//! Atajos de teclado de la aplicación (los mismos que Surf).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    NewTab,
    CloseTab,
    ReopenTab,
    FocusUrl,
    NextTab,
    PrevTab,
    /// Ctrl+1…9 → `SelectTab(0…8)`: la casilla 0 es el escritorio y las siguientes, las pestañas en orden visual
    /// (fijadas primero); ver `select_target`.
    SelectTab(usize),
    ToggleSidebar,
    ToggleNotes,
    ToggleStuff,
    /// Ctrl+N: nota nueva abierta como pestaña.
    NewNote,
    Fullscreen,
    Escape,
    /// Abre (o trae al frente) la ventana de Ajustes: Ctrl+, y el botón ☰.
    OpenSettings,
    /// Órdenes sobre la página activa (ver `plumb/`).
    Page(PageCmd),
    /// El resto de atajos que enseña el menú ☰ (Ctrl+R, Ctrl+Shift+C, Ctrl+Y, Alt+X…): hacen lo mismo que su fila.
    Menu(MenuCmd),
}

pub use crate::glue::appmenu::Cmd as MenuCmd;

/// Ctrl+F, Ctrl+P y el zoom (Ctrl + `+`/`=`, Ctrl + `-`, Ctrl+0), como Surf.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageCmd {
    Find,
    Print,
    ZoomIn,
    ZoomOut,
    ZoomReset,
}

const VK_TAB: u32 = 0x09;
const VK_ESCAPE: u32 = 0x1B;
const VK_F11: u32 = 0x7A;
const VK_OEM_COMMA: u32 = 0xBC;
const VK_OEM_PLUS: u32 = 0xBB;
const VK_OEM_MINUS: u32 = 0xBD;
const VK_ADD: u32 = 0x6B;
const VK_SUBTRACT: u32 = 0x6D;
const VK_NUMPAD0: u32 = 0x60;

pub fn action(vk: u32, ctrl: bool, shift: bool, alt: bool) -> Option<Action> {
    let ch = char::from_u32(vk).unwrap_or('\0');
    if alt {
        // Atajos con Alt del menú ☰ de Surf.
        return match (ctrl, shift, ch) {
            (false, false, 'X') => Some(Action::Menu(MenuCmd::ToggleRight)),
            (true, true, 'B') => Some(Action::Menu(MenuCmd::TabsOrientation)),
            (true, false, 'R') => Some(Action::Menu(MenuCmd::ReloadApp)),
            (true, true, 'R') => Some(Action::Menu(MenuCmd::ForceReloadApp)),
            _ => None,
        };
    }
    Some(match (ctrl, shift, vk, ch) {
        (true, false, _, 'T') => Action::NewTab,
        (true, true, _, 'T') => Action::ReopenTab,
        (true, false, _, 'W') => Action::CloseTab,
        (true, false, _, 'L') => Action::FocusUrl,
        (true, true, _, 'B') => Action::ToggleSidebar,
        (true, false, _, 'E') => Action::ToggleNotes,
        (true, false, _, 'O') => Action::ToggleStuff,
        (true, false, _, 'N') => Action::NewNote,
        (true, false, VK_TAB, _) => Action::NextTab,
        (true, true, VK_TAB, _) => Action::PrevTab,
        (true, true, _, '1') => Action::Menu(MenuCmd::Screenshot),
        (true, false, _, '1'..='9') => Action::SelectTab((vk - 0x31) as usize),
        (true, false, VK_OEM_COMMA, _) => Action::OpenSettings,
        (true, false, _, 'F') => Action::Page(PageCmd::Find),
        (true, false, _, 'P') => Action::Page(PageCmd::Print),
        (true, false, _, 'R') => Action::Menu(MenuCmd::Reload),
        (true, true, _, 'R') => Action::Menu(MenuCmd::ForceReload),
        (true, true, _, 'C') => Action::Menu(MenuCmd::CopyUrl),
        (true, true, _, 'I') => Action::Menu(MenuCmd::DevTools),
        (true, false, _, 'Y') => Action::Menu(MenuCmd::History),
        // Surf: Plus/Equal/BracketRight amplían (en el teclado español «+» es VK_OEM_PLUS), Minus reduce, 0 restablece.
        (true, _, VK_OEM_PLUS | VK_ADD, _) => Action::Page(PageCmd::ZoomIn),
        (true, false, VK_OEM_MINUS | VK_SUBTRACT, _) => Action::Page(PageCmd::ZoomOut),
        (true, false, 0x30 | VK_NUMPAD0, _) => Action::Page(PageCmd::ZoomReset),
        (false, false, VK_F11, _) => Action::Fullscreen,
        (false, false, VK_ESCAPE, _) => Action::Escape,
        _ => return None,
    })
}

/// Destino de `SelectTab(n)`: `None` = el escritorio (Ctrl+1); `Some(k)` = la k-ésima pestaña del orden visual
/// (Ctrl+2 = la primera fijada, Ctrl+3 = la segunda…).
pub fn select_target(n: usize) -> Option<usize> {
    n.checked_sub(1)
}

/// Atajos de la aplicación que también usan las webs (rehacer, buscar, centrar, abrir…): la página los ve primero y, si
/// los usa (`preventDefault`), la aplicación no hace nada. El resto (pestañas, ventana, zoom) son siempre de la aplicación.
pub fn page_first(a: Action) -> bool {
    matches!(
        a,
        Action::ToggleNotes
            | Action::ToggleStuff
            | Action::Page(PageCmd::Find | PageCmd::Print)
            | Action::Menu(MenuCmd::Reload | MenuCmd::ForceReload | MenuCmd::CopyUrl | MenuCmd::History)
    )
}

/// ¿Se la quedamos a la web? (Escape no: la web la necesita; la app solo la mira si tiene algo abierto.)
pub fn is_app_shortcut(vk: u32, ctrl: bool, shift: bool, alt: bool) -> bool {
    matches!(action(vk, ctrl, shift, alt), Some(a) if a != Action::Escape)
}

/// Traducción de las teclas de egui (foco en la interfaz) a la misma tabla.
pub fn from_egui(key: egui::Key, m: egui::Modifiers) -> Option<Action> {
    use egui::Key::*;
    let vk = match key {
        T => 'T' as u32,
        W => 'W' as u32,
        L => 'L' as u32,
        B => 'B' as u32,
        E => 'E' as u32,
        O => 'O' as u32,
        N => 'N' as u32,
        F => 'F' as u32,
        P => 'P' as u32,
        R => 'R' as u32,
        C => 'C' as u32,
        I => 'I' as u32,
        Y => 'Y' as u32,
        X => 'X' as u32,
        Plus | Equals => VK_OEM_PLUS,
        Minus => VK_OEM_MINUS,
        Num0 => 0x30,
        Tab => VK_TAB,
        Escape => VK_ESCAPE,
        F11 => VK_F11,
        Comma => VK_OEM_COMMA,
        // Con Mayús, egui da el signo de la tecla en vez del número.
        Num1 | Exclamationmark => 0x31,
        Num2 => 0x32,
        Num3 => 0x33,
        Num4 => 0x34,
        Num5 => 0x35,
        Num6 => 0x36,
        Num7 => 0x37,
        Num8 => 0x38,
        Num9 => 0x39,
        _ => return None,
    };
    action(vk, m.ctrl, m.shift, m.alt)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cada atajo que enseña el menú ☰ (y que hace algo) tiene que funcionar también con el teclado.
    #[test]
    fn menu_accelerators_are_shortcuts() {
        let st = crate::glue::appmenu::State { has_tab: true, ..Default::default() };
        for (_, items) in crate::glue::appmenu::menu(&st) {
            for it in items.into_iter().flatten() {
                if it.accel.is_empty() || it.reason(&st).is_some() || ["Ctrl+X", "Ctrl+C", "Ctrl+V", "Ctrl+A"].contains(&it.accel) {
                    continue;
                }
                let (mut ctrl, mut shift, mut alt, mut key) = (false, false, false, "");
                for part in it.accel.split('+').filter(|p| !p.is_empty()) {
                    match part {
                        "Ctrl" => ctrl = true,
                        "Shift" => shift = true,
                        "Alt" => alt = true,
                        k => key = k,
                    }
                }
                let vk = match key {
                    "," => VK_OEM_COMMA,
                    "-" => VK_OEM_MINUS,
                    "" => VK_OEM_PLUS,
                    "F11" => VK_F11,
                    k => k.chars().next().unwrap_or('\0') as u32,
                };
                assert!(action(vk, ctrl, shift, alt).is_some(), "{} ({}) sin atajo", it.label, it.accel);
            }
        }
    }

    /// Ctrl+1 = escritorio, Ctrl+2 = primera pestaña del orden visual…; Ctrl+Mayús+1 sigue siendo la captura. Igual
    /// desde la interfaz (egui) que desde una página (la tecla virtual que manda WebView2).
    #[test]
    fn digit_shortcuts_desktop_then_tabs() {
        for (k, d) in ('1'..='9').enumerate() {
            let vk = d as u32;
            assert_eq!(action(vk, true, false, false), Some(Action::SelectTab(k)));
            assert!(is_app_shortcut(vk, true, false, false), "Ctrl+{d} tiene que quitárselo a la página");
        }
        assert_eq!(select_target(0), None);
        assert_eq!(select_target(1), Some(0));
        assert_eq!(select_target(8), Some(7));
        assert_eq!(action('1' as u32, true, true, false), Some(Action::Menu(MenuCmd::Screenshot)));
        assert_eq!(from_egui(egui::Key::Num1, egui::Modifiers::CTRL), Some(Action::SelectTab(0)));
        assert_eq!(from_egui(egui::Key::Num2, egui::Modifiers::CTRL), Some(Action::SelectTab(1)));
        let ctrl_shift = egui::Modifiers { ctrl: true, shift: true, ..Default::default() };
        assert_eq!(from_egui(egui::Key::Exclamationmark, ctrl_shift), Some(Action::Menu(MenuCmd::Screenshot)));
        // Sin Ctrl, los números son de la página.
        assert_eq!(action('2' as u32, false, false, false), None);
    }

    #[test]
    fn copy_and_cut_stay_with_the_page() {
        assert_eq!(action('C' as u32, true, false, false), None);
        assert_eq!(action('X' as u32, true, false, false), None);
        assert_eq!(action('C' as u32, true, true, false), Some(Action::Menu(MenuCmd::CopyUrl)));
        assert_eq!(action('X' as u32, false, false, true), Some(Action::Menu(MenuCmd::ToggleRight)));
    }
}

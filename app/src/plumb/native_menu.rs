//! Menú nativo de Windows (`TrackPopupMenu`, como el ☰ de `glue/appmenu.rs`) a partir de filas del kit.
//!
//! El menú de clic derecho de la página en Surf es nativo (`Menu.popup` de Electron, spec 27): mismas filas, orden,
//! submenús y estados; aquí se construyen con `kit::context_menu::Item` (lo que ya montan `plumb::menu` y
//! `contexts::ui::ctx_page_menu`) y se enseñan con Win32. Los submenús con buscador del kit pasan a submenús nativos
//! normales (Surf no tiene buscador en el nativo).
use crate::kit::context_menu::Item;

/// Fila ya numerada para Win32 (o para el control de pruebas).
#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Sep,
    /// `cmd` = identificador de la orden de Win32 (1…); `text` ya escapado (`&` → `&&`).
    Cmd { cmd: u32, text: String, grayed: bool },
    Sub { text: String, grayed: bool, items: Vec<Node> },
}

/// Numera las filas: `ids[cmd - 1]` = `(id, arg)` de la fila con ese número.
pub fn layout(items: &[Item]) -> (Vec<Node>, Vec<(&'static str, u64)>) {
    fn walk(items: &[Item], ids: &mut Vec<(&'static str, u64)>) -> Vec<Node> {
        items
            .iter()
            .map(|it| match it {
                Item::Separator => Node::Sep,
                Item::Action(a) => {
                    ids.push((a.id, a.arg));
                    Node::Cmd { cmd: ids.len() as u32, text: escape(&a.label), grayed: a.disabled }
                }
                Item::Sub(s) => Node::Sub { text: escape(&s.label), grayed: s.disabled || s.items.is_empty(), items: walk(&s.items, ids) },
            })
            .collect()
    }
    let mut ids = Vec::new();
    let nodes = walk(items, &mut ids);
    (nodes, ids)
}

/// `&` es el prefijo de las teclas de acceso en Win32: un nombre de contexto con «&» lo tiene que llevar doble.
fn escape(s: &str) -> String {
    s.replace('&', "&&")
}

/// Busca una fila por `id` (y `arg`, si se da) en todo el árbol (para `{"plumb":"pick:…"}`).
pub fn find(items: &[Item], id: &str, arg: Option<u64>) -> Option<(&'static str, u64)> {
    items.iter().find_map(|it| match it {
        Item::Action(a) if a.id == id && !a.disabled && arg.is_none_or(|x| x == a.arg) => Some((a.id, a.arg)),
        Item::Sub(s) if !s.disabled => find(&s.items, id, arg),
        _ => None,
    })
}

/// Texto del árbol para el registro de pruebas: `["Abrir en pestaña nueva", "Abrir en el contexto ▸ [A, B]", "—", …]`;
/// las desactivadas llevan `(off)`.
pub fn describe(items: &[Item]) -> Vec<String> {
    items
        .iter()
        .map(|it| match it {
            Item::Separator => "—".to_owned(),
            Item::Action(a) => format!("{}{}", a.label, if a.disabled { " (off)" } else { "" }),
            Item::Sub(s) => format!("{} ▸ [{}]", s.label, describe(&s.items).join(", ")),
        })
        .collect()
}

/// Enseña el menú en `at` (coordenadas de pantalla) y devuelve la fila elegida. Bloquea mientras está abierto, como
/// `Menu.popup` de Surf y el ☰.
#[cfg(windows)]
pub fn popup(owner: windows::Win32::Foundation::HWND, items: &[Item], at: windows::Win32::Foundation::POINT) -> Option<(&'static str, u64)> {
    use windows::core::HSTRING;
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{AppendMenuW, CreatePopupMenu, DestroyMenu, PostMessageW, SetForegroundWindow, TrackPopupMenu, HMENU, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING, TPM_LEFTALIGN, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TPM_TOPALIGN, WM_CANCELMODE};

    fn build(menu: HMENU, nodes: &[Node]) {
        // SAFETY: `menu` es un menú recién creado por `popup`; los submenús quedan dentro de él.
        unsafe {
            for n in nodes {
                match n {
                    Node::Sep => {
                        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
                    }
                    Node::Cmd { cmd, text, grayed } => {
                        let flags = if *grayed { MF_STRING | MF_GRAYED } else { MF_STRING };
                        let _ = AppendMenuW(menu, flags, *cmd as usize, &HSTRING::from(text.as_str()));
                    }
                    Node::Sub { text, grayed, items } => {
                        let Ok(sub) = CreatePopupMenu() else { continue };
                        build(sub, items);
                        let flags = if *grayed { MF_POPUP | MF_GRAYED } else { MF_POPUP };
                        let _ = AppendMenuW(menu, flags, sub.0 as usize, &HSTRING::from(text.as_str()));
                    }
                }
            }
        }
    }

    let (nodes, ids) = layout(items);
    // SAFETY: menú Win32 creado, enseñado y destruido aquí; el dueño es la ventana principal.
    unsafe {
        let root = CreatePopupMenu().ok()?;
        build(root, &nodes);
        // Solo pruebas (igual que el ☰): cerrar el menú al cabo de N ms (el control de pruebas no llega a un menú nativo).
        if let Some(ms) = std::env::var("SURF_TEST_MENU_CANCEL_MS").ok().and_then(|v| v.parse::<u64>().ok()) {
            let h = owner.0 as isize;
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(ms));
                // SAFETY: mensaje a la ventana principal; si ya no existe, no pasa nada.
                let _ = PostMessageW(Some(HWND(h as *mut _)), WM_CANCELMODE, WPARAM(0), LPARAM(0));
            });
        }
        let _ = SetForegroundWindow(owner);
        let id = TrackPopupMenu(root, TPM_RETURNCMD | TPM_NONOTIFY | TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RIGHTBUTTON, at.x, at.y, None, owner, None);
        // Destruir el menú raíz destruye también los submenús.
        let _ = DestroyMenu(root);
        let k = id.0 as usize;
        (k >= 1).then(|| ids.get(k - 1).copied()).flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<Item> {
        vec![
            Item::action("page.open-tab", "", "Abrir en pestaña nueva"),
            Item::sub("", "Abrir en el contexto", vec![Item::action("page.open-ctx", "", "A & B").arg(0), Item::sub("", "Más contextos", vec![Item::action("page.open-ctx", "", "C").arg(1)])]),
            Item::sep(),
            Item::action("page.cut", "", "Cortar").disabled(true),
        ]
    }

    #[test]
    fn numbering_maps_back_to_ids_and_args() {
        let (nodes, ids) = layout(&sample());
        assert_eq!(ids, vec![("page.open-tab", 0), ("page.open-ctx", 0), ("page.open-ctx", 1), ("page.cut", 0)]);
        let Node::Sub { text, items, .. } = &nodes[1] else { panic!("submenú") };
        assert_eq!(text, "Abrir en el contexto");
        assert_eq!(items[0], Node::Cmd { cmd: 2, text: "A && B".into(), grayed: false });
        assert!(matches!(&items[1], Node::Sub { items, .. } if items[0] == Node::Cmd { cmd: 3, text: "C".into(), grayed: false }));
        assert_eq!(nodes[2], Node::Sep);
        assert_eq!(nodes[3], Node::Cmd { cmd: 4, text: "Cortar".into(), grayed: true });
    }

    #[test]
    fn find_walks_submenus_and_skips_disabled() {
        let items = sample();
        assert_eq!(find(&items, "page.open-ctx", Some(1)), Some(("page.open-ctx", 1)));
        assert_eq!(find(&items, "page.open-ctx", None), Some(("page.open-ctx", 0)));
        assert_eq!(find(&items, "page.cut", None), None);
        assert_eq!(describe(&items)[1], "Abrir en el contexto ▸ [A & B, Más contextos ▸ [C]]");
        assert_eq!(describe(&items)[3], "Cortar (off)");
    }
}

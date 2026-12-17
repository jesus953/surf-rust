//! Pruebas baratas de la pieza: reglas de descarte, historial (deduplicado, pila, exclusiones), orden de las
//! sugerencias, sesión (ida y vuelta, recuperación tras corrupción), pila de cerradas, colocación de la ventana.
use std::time::Duration;

use super::closed::{ClosedStack, CAPACITY};
use super::history::{self, Section, Stack, Step};
use super::saver::{decide, Facts, Verdict};
use super::winstate::fit;
use crate::state::{SavedTab, Session};

fn tmpdir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("surf-life-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

// ── Ahorro de memoria ──

fn bg(idle_s: u64) -> Facts {
    Facts { loaded: true, idle: Duration::from_secs(idle_s), ..Default::default() }
}

#[test]
fn saver_discards_idle_background_tabs() {
    let lim = Some(Duration::from_secs(60));
    assert_eq!(decide(&bg(10), lim), Verdict::Keep);
    assert_eq!(decide(&bg(30), lim), Verdict::Suspend);
    assert_eq!(decide(&Facts { suspended: true, ..bg(40) }, lim), Verdict::Keep);
    assert_eq!(decide(&bg(60), lim), Verdict::Discard);
    assert_eq!(decide(&Facts { suspended: true, ..bg(61) }, lim), Verdict::Discard);
}

#[test]
fn saver_never_touches_protected_tabs() {
    let lim = Some(Duration::from_secs(60));
    // Activa, sonando, con vídeo con sonido o con cámara: no se toca y el reloj vuelve a cero.
    for f in [Facts { active: true, ..bg(999) }, Facts { audible: true, ..bg(999) }, Facts { media: true, ..bg(999) }, Facts { capturing: true, ..bg(999) }, Facts { downloading: true, ..bg(999) }, Facts { linked: true, ..bg(999) }] {
        assert_eq!(decide(&f, lim), Verdict::Reset, "{f:?}");
    }
    // Formulario sin enviar, colgada o sin cargar: se deja.
    for f in [Facts { dirty_form: true, ..bg(999) }, Facts { crashed: true, ..bg(999) }, Facts { loaded: false, ..bg(999) }] {
        assert_eq!(decide(&f, lim), Verdict::Keep, "{f:?}");
    }
    // «Nunca»: nada.
    assert_eq!(decide(&bg(99_999), None), Verdict::Keep);
}

#[test]
fn saver_suspends_at_half_capped_at_five_minutes() {
    assert_eq!(super::saver::suspend_after(Duration::from_secs(60)), Duration::from_secs(30));
    assert_eq!(super::saver::suspend_after(Duration::from_secs(3600)), Duration::from_secs(300));
}

// ── Historial ──

#[test]
fn history_dedupe_like_surf() {
    let mut s = Stack::default();
    assert_eq!(s.step("https://example.com/a"), Step::Record);
    // Misma página según Surf: http/https, www., barra final.
    assert_eq!(s.step("http://www.example.com/a/"), Step::Same);
    assert_eq!(s.step("https://example.com/b"), Step::Record);
    // YouTube: solo cuenta ?v=.
    assert_eq!(s.step("https://www.youtube.com/watch?v=abc123&t=10"), Step::Record);
    assert_eq!(s.step("https://youtube.com/watch?v=abc123&list=xyz"), Step::Same);
    assert_eq!(s.entries.len(), 3);
}

#[test]
fn history_back_forward_and_truncate() {
    let mut s = Stack::default();
    for u in ["https://a.com/", "https://b.com/", "https://c.com/"] {
        assert_eq!(s.step(u), Step::Record);
    }
    assert_eq!(s.step("https://b.com/"), Step::Moved); // atrás
    assert_eq!(s.step("https://c.com/"), Step::Moved); // adelante
    assert_eq!(s.step("https://b.com/"), Step::Moved);
    assert_eq!(s.step("https://d.com/"), Step::Record); // corta c
    assert_eq!(s.entries.iter().map(|e| e.1.as_str()).collect::<Vec<_>>(), ["https://a.com/", "https://b.com/", "https://d.com/"]);
}

#[test]
fn history_exclusions() {
    for u in ["about:blank", "edge://settings", "chrome-extension://abc/popup.html", "extension://x", "http://surfnote.localhost/index.html", "data:text/html,hi", "surf://resource/abc", ""] {
        assert!(history::excluded(u), "{u}");
    }
    for u in ["https://example.com", "http://127.0.0.1:8771/a.html", "http://localhost:3000/", "file:///C:/x.pdf"] {
        assert!(!history::excluded(u), "{u}");
    }
    let mut s = Stack::default();
    assert_eq!(s.step("about:blank"), Step::Skip);
    assert!(s.entries.is_empty());
}

#[test]
fn restored_tab_reload_is_not_a_visit() {
    let mut s = Stack::seed("https://example.com/");
    assert_eq!(s.step("https://example.com"), Step::Same);
}

#[test]
fn history_writes_through_store() {
    use surf_store::Store;
    let dir = tmpdir("store");
    let store = Store::open_or_create(&dir).unwrap();
    let mut st = Stack::default();
    for u in ["https://example.com/x", "https://www.example.com/x/", "https://example.org/"] {
        if st.step(u) == Step::Record {
            let e = store.add_navigation(u, "").unwrap();
            st.set_current_id(e.id);
        }
    }
    store.set_history_title(st.current_id().unwrap(), "Org").unwrap();
    assert_eq!(store.history_count().unwrap(), 2);
    let host = store.search_history_by_hostname_prefix("exam", None).unwrap();
    let hist = store.search_history("example", None).unwrap();
    let s = history::build("exam", &host, &hist);
    // «Hostname» = la visita más reciente cuyo host empieza por el texto.
    assert_eq!(s.host.as_ref().unwrap().name, "example.org");
    // La de «History» que repite la de «Hostname» se quita; queda la otra.
    assert!(s.history.iter().all(|h| !surf_store::urls::same_page(&h.url, "https://example.org/")));
    assert_eq!(s.history.len(), 1);
    drop(store);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn suggestion_names_and_twins() {
    let e = |id: &str, url: &str, title: &str| surf_store::HistoryEntry {
        id: id.into(),
        entry_type: "Navigation".into(),
        url: Some(url.into()),
        title: Some(title.into()),
        search_query: None,
        created_at: String::new(),
        updated_at: String::new(),
    };
    let hist = [e("1", "https://www.foo.com/a", "Foo"), e("2", "https://foo.com/b", "Foo"), e("3", "about:blank", "Nada"), e("4", "https://bar.com/", "")];
    let s = history::build("foo", &[], &hist);
    assert_eq!(s.history.len(), 3);
    assert_eq!(s.history[0].name, "Foo  —  foo.com/a");
    assert_eq!(s.history[2].name, "bar.com");
    assert_eq!(history::bare_url("https://www.ejemplo.es/"), "ejemplo.es");
}

#[test]
fn suggestion_order_like_surf() {
    use Section::*;
    // Texto que parece dominio: Navigate primero y seleccionada; luego Hostname, pestañas, historial.
    let (rows, sel) = history::layout("example.com", true, 2, 3);
    let secs: Vec<Section> = rows.iter().map(|r| r.0).collect();
    assert_eq!(secs, [Navigate, Hostname, OpenTabs, OpenTabs, History, History, History]);
    assert_eq!(sel, 0);
    // Búsqueda con dominio en el historial: se preselecciona «Hostname».
    let (rows, sel) = history::layout("exam", true, 0, 1);
    assert_eq!(rows.iter().map(|r| r.0).collect::<Vec<_>>(), [Search, Hostname, History]);
    assert_eq!(sel, 1);
    // Sin dominio: «Search» seleccionada; como mucho 5 de cada.
    let (rows, sel) = history::layout("hola mundo", false, 9, 9);
    assert_eq!(rows.len(), 1 + 5 + 5);
    assert_eq!(sel, 0);
    assert!(history::layout("  ", true, 1, 1).0.is_empty());
}

#[test]
fn navigation_or_search() {
    for q in ["example.com", "https://x.org/a b", "localhost:3000", "127.0.0.1", "192.168.1.1/x", "about:blank", "foo:bar", "sub.dominio.es/ruta"] {
        assert_eq!(history::is_navigation(q), !q.contains(' '), "{q}");
    }
    for q in ["hola", "are you ok", "foo.b", "1.5", "ejemplo.com:8080x y"] {
        assert!(!history::is_navigation(q), "{q}");
    }
}

// ── Sesión ──

fn sample() -> Session {
    Session {
        tabs: vec![
            SavedTab { url: "https://a.com/".into(), title: "A".into(), pinned: true, custom_title: String::new() },
            SavedTab { url: "https://b.com/".into(), title: "B".into(), pinned: false, custom_title: "Mía".into() },
        ],
        active: 1,
        sidebar_hidden: true,
        sidebar_width: 300.0,
    }
}

fn json(s: &Session) -> String {
    serde_json::to_string(s).unwrap()
}

#[test]
fn session_round_trip() {
    let dir = tmpdir("ses");
    sample().save(&dir);
    let back = Session::load(&dir).unwrap();
    assert_eq!(json(&back), json(&sample()));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn session_recovers_from_corruption() {
    let dir = tmpdir("ses-bad");
    let mut first = sample();
    first.active = 0;
    first.save(&dir);
    sample().save(&dir); // la anterior queda en .bak
    // Corte a mitad de escritura: session.json truncado.
    let p = Session::path(&dir);
    let full = std::fs::read(&p).unwrap();
    std::fs::write(&p, &full[..full.len() / 2]).unwrap();
    let back = Session::load(&dir).unwrap();
    assert_eq!(back.active, 0, "se usa la copia anterior");
    // Sin session.json (se cortó entre los dos renombrados): también la copia.
    std::fs::remove_file(&p).unwrap();
    assert!(Session::load(&dir).is_some());
    // Todo roto: sesión vacía (el que llama usa Default).
    std::fs::write(&p, b"{").unwrap();
    std::fs::write(p.with_extension("json.bak"), b"basura").unwrap();
    let _ = std::fs::remove_file(p.with_extension("json.tmp"));
    assert!(Session::load(&dir).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

// ── Pila de cerradas ──

#[test]
fn closed_stack_is_lifo_capped_at_96() {
    let mut c = ClosedStack::default();
    for i in 0..100 {
        c.push(SavedTab { url: format!("https://t{i}.com/"), ..Default::default() }, i, None);
    }
    assert_eq!(c.len(), CAPACITY);
    let top = c.pop().unwrap();
    assert_eq!(top.tab.url, "https://t99.com/");
    assert_eq!(top.index, 99);
    c.retain(|t| t.url != "https://t98.com/");
    assert_eq!(c.pop().unwrap().tab.url, "https://t97.com/");
    // Las 4 más antiguas se perdieron.
    let mut last = None;
    while let Some(t) = c.pop() {
        last = Some(t.tab.url);
    }
    assert_eq!(last.as_deref(), Some("https://t4.com/"));
}

// ── Ventana ──

#[test]
fn window_fit_keeps_visible_and_rescues_lost() {
    let work = [0, 0, 1920, 1040];
    assert_eq!(fit([100, 100, 1500, 950], work), [100, 100, 1500, 950]);
    // En un monitor que ya no está (a la derecha): vuelve dentro.
    assert_eq!(fit([3000, 100, 1500, 950], work), [420, 90, 1500, 950]);
    // Más grande que la pantalla: se encoge.
    assert_eq!(fit([-50, -400, 2560, 1438], work), [0, 0, 1920, 1040]);
    // La barra de título por encima del borde superior: se baja.
    assert_eq!(fit([100, -300, 800, 600], work), [100, 0, 800, 600]);
}

// ── Limpiador de YouTube ──

#[test]
fn shorts_become_watch() {
    use super::page::shorts_to_watch;
    assert_eq!(shorts_to_watch("https://www.youtube.com/shorts/AbC_12-x?feature=share", true).as_deref(), Some("https://www.youtube.com/watch?v=AbC_12-x"));
    assert_eq!(shorts_to_watch("https://m.youtube.com/shorts/abcdef", true).as_deref(), Some("https://www.youtube.com/watch?v=abcdef"));
    assert_eq!(shorts_to_watch("https://www.youtube.com/shorts/abc", true), None);
    assert_eq!(shorts_to_watch("https://www.youtube.com/shorts/abcdefg", false), None);
    assert_eq!(shorts_to_watch("https://notyoutube.com/shorts/abcdefg", true), None);
    let js = super::page::yt_script(3);
    assert!(js.contains("ytd-reel-shelf-renderer") && js.contains("ytd-watch-flexy #related") && js.contains("apply(1,1)"));
}

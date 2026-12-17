//! Datos del bloc de notas sobre `surf-store` (mismo formato y efectos que Surf al guardar). Toda escritura de una
//! nota pasa por aquí. Reglas de seguridad (las notas del usuario son lo único que no se puede estropear):
//! - solo se escribe en una nota que existe y cuyo id es el que dijo el editor;
//! - un guardado con el mismo contenido no toca nada (`write_note` devuelve `false`);
//! - antes de la primera escritura de cada nota en esta sesión se guarda una copia del contenido anterior en
//!   `<perfil>/notes_backup/<id>/<fecha>.html` (se conservan las 5 últimas).
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use surf_store::{NoteInfo, Store};

/// Copias de seguridad que se conservan por nota.
const BACKUPS_KEPT: usize = 5;

pub struct NoteData {
    store: Store,
    profile: PathBuf,
    /// Notas de las que ya se guardó copia en esta sesión.
    backed_up: HashSet<String>,
}

/// ¿Está vacío para Surf el HTML de una nota? (nada, o solo párrafos vacíos).
pub fn html_is_empty(html: &str) -> bool {
    surf_store::text::note_html_is_empty(html)
}

impl NoteData {
    /// Abre los datos de `<perfil>/sffs_backend` (los crea vacíos, con el esquema de Surf, si aún no existen).
    pub fn open(profile: &Path) -> Result<Self, String> {
        let store = Store::open_or_create(profile).map_err(|e| e.to_string())?;
        Ok(Self { store, profile: profile.to_path_buf(), backed_up: HashSet::new() })
    }

    pub fn resources_dir(&self) -> PathBuf {
        self.store.resources_dir().to_path_buf()
    }

    /// Todas las notas, de la más reciente a la más antigua (lo que carga el bloc de notas de Surf).
    pub fn list(&self) -> Vec<NoteInfo> {
        self.store.list_notes(true).unwrap_or_default()
    }

    pub fn get(&self, id: &str) -> Option<NoteInfo> {
        self.store.get_note(id).ok().flatten()
    }

    /// HTML guardado de la nota, o `None` si no existe o no se puede leer (en ese caso no se debe cargar nada
    /// en el editor: un editor vacío acabaría guardándose encima).
    pub fn read(&self, id: &str) -> Option<String> {
        self.get(id)?;
        self.store.read_note(id).ok()
    }

    /// Guarda lo que envía el editor. `Ok(true)` si se escribió, `Ok(false)` si era idéntico a lo guardado.
    pub fn save(&mut self, id: &str, html: &str) -> Result<bool, String> {
        let Some(info) = self.get(id) else { return Err("la nota ya no existe".into()) };
        let old = self.store.read_note(id).map_err(|e| e.to_string())?;
        if old == html {
            return Ok(false);
        }
        if !self.backed_up.contains(id) {
            if !html_is_empty(&old) {
                self.backup(&info.id, &old)?;
            }
            self.backed_up.insert(id.to_owned());
        }
        self.store.write_note(id, html).map_err(|e| e.to_string())
    }

    /// Copia el contenido anterior antes de pisarlo. Si la copia falla, el guardado no sigue.
    fn backup(&self, id: &str, old: &str) -> Result<(), String> {
        let dir = self.profile.join("notes_backup").join(id);
        std::fs::create_dir_all(&dir).map_err(|e| format!("copia de seguridad: {e}"))?;
        let stamp = surf_store::time::now_iso().replace([':', '.'], "-");
        std::fs::write(dir.join(format!("{stamp}.html")), old.as_bytes()).map_err(|e| format!("copia de seguridad: {e}"))?;
        // Se quedan las más recientes (el nombre ordena por fecha).
        let mut files: Vec<PathBuf> = std::fs::read_dir(&dir).map(|d| d.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "html")).collect()).unwrap_or_default();
        files.sort();
        let extra = files.len().saturating_sub(BACKUPS_KEPT);
        for f in files.into_iter().take(extra) {
            let _ = std::fs::remove_file(f);
        }
        Ok(())
    }

    /// Nota nueva vacía (oculta en «Mis cosas» hasta que tenga algo, como en Surf) o con título.
    pub fn create(&self, title: &str) -> Result<NoteInfo, String> {
        self.store.create_note((!title.is_empty()).then_some(title), None).map_err(|e| e.to_string())
    }

    pub fn rename(&self, id: &str, title: &str) -> Result<(), String> {
        self.store.rename_note(id, title).map_err(|e| e.to_string())
    }

    /// Borrado real, como Surf. Antes deja una copia del contenido en `notes_backup` (Surf no tiene papelera).
    pub fn delete(&mut self, id: &str) -> Result<(), String> {
        if let Ok(old) = self.store.read_note(id) {
            if !html_is_empty(&old) {
                self.backup(id, &old)?;
            }
        }
        self.backed_up.remove(id);
        self.store.delete_note(id).map_err(|e| e.to_string())
    }

    /// Lo que hace Surf con la nota que se abandona: si quedó vacía y sin título, se borra.
    pub fn delete_if_empty(&self, id: &str) -> bool {
        self.store.delete_note_if_empty(id).unwrap_or(false)
    }

    /// Búsqueda por texto entre las notas (título o contenido), como el selector de notas de Surf.
    pub fn search(&self, query: &str) -> Vec<NoteInfo> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return self.list();
        }
        // Coincidencias de título primero; después las de contenido que dé el índice de Surf.
        let all = self.list();
        let mut out: Vec<NoteInfo> = all.iter().filter(|n| n.title.to_lowercase().contains(&q)).cloned().collect();
        let opts = surf_store::SearchOptions { filters: Some(vec![surf_store::TagFilter::deleted(false)]), kind: Some(surf_store::KindFilter::Notes), short_fallback: true, ..Default::default() };
        if let Ok(res) = self.store.search(query, &opts) {
            for hit in &res.resources {
                let id = &hit.resource.id;
                if !out.iter().any(|n| &n.id == id) {
                    if let Some(n) = all.iter().find(|n| &n.id == id) {
                        out.push(n.clone());
                    }
                }
            }
        }
        out
    }
}

/// Antigüedad como la pinta Surf en el selector de notas («2mo ago»): ver `relative_time`.
pub fn age(updated_at: &str) -> String {
    let now = surf_store::time::parse(&surf_store::time::now());
    match (surf_store::time::parse(updated_at), now) {
        (Some(t), Some(now)) => relative_time((now - t).num_seconds()),
        _ => String::new(),
    }
}

/// Antigüedad como la escribe Surf (`formatDistanceToNow` de date-fns con sus abreviaturas: «just now», «5m ago»,
/// «3h ago», «2d ago», «4mo ago», «1y ago»; no hay semanas). Los cortes y redondeos son los de date-fns.
pub fn relative_time(secs: i64) -> String {
    let s = secs.max(0);
    let minutes = ((s as f64) / 60.0).round() as i64;
    let body = if minutes < 1 {
        return "just now".into();
    } else if minutes < 45 {
        format!("{minutes}m")
    } else if minutes < 90 {
        "1h".into()
    } else if minutes < 1440 {
        format!("{}h", ((minutes as f64) / 60.0).round() as i64)
    } else if minutes < 2520 {
        "1d".into()
    } else if minutes < 43200 {
        format!("{}d", ((minutes as f64) / 1440.0).round() as i64)
    } else if minutes < 86400 {
        format!("{}mo", ((minutes as f64) / 43200.0).round() as i64)
    } else {
        // Meses naturales aproximados (30.44 días); a partir de 12, años: «about», «over» y «almost» de date-fns.
        let months = (s as f64 / 86400.0 / 30.44).floor() as i64;
        if months < 12 {
            format!("{}mo", ((minutes as f64) / 43200.0).round() as i64)
        } else {
            let (years, rest) = (months / 12, months % 12);
            format!("{}y", if rest < 9 { years } else { years + 1 })
        }
    };
    format!("{body} ago")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_profile(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("surf-notes-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("perfil temporal");
        dir
    }

    /// Texto inventado con las estructuras de las notas reales (títulos, listas, tabla, bloques de IA, `data-uuid`).
    const SAMPLE: &str = concat!(
        "<h1 data-uuid=\"a1\">Título</h1><p data-uuid=\"a2\">Párrafo con <strong>negrita</strong>, <em>cursiva</em>, <code>código</code> y ",
        "<a target=\"_blank\" rel=\"noopener noreferrer nofollow\" href=\"https://example.com/\">enlace</a>.</p>",
        "<ul data-uuid=\"a3\"><li data-uuid=\"a4\"><p data-uuid=\"a5\">uno</p></li></ul>",
        "<table data-uuid=\"a6\" style=\"min-width: 50px\"><colgroup><col style=\"min-width: 25px\"><col style=\"min-width: 25px\"></colgroup><tbody>",
        "<tr><th colspan=\"1\" rowspan=\"1\"><p data-uuid=\"a7\">A</p></th><th colspan=\"1\" rowspan=\"1\"><p data-uuid=\"a8\">B</p></th></tr></tbody></table>",
        "<generation data-id=\"g1\" data-status=\"completed\"><output data-id=\"o1\" data-uuid=\"a9\"><p data-uuid=\"b1\">respuesta — ñ 日本 🙂</p></output></generation><hr><p data-uuid=\"b2\"></p>"
    );

    fn file_bytes(d: &NoteData, id: &str) -> Vec<u8> {
        std::fs::read(d.get(id).expect("nota").path).expect("fichero de la nota")
    }

    /// Cargar → editar → guardar → volver a abrir: se conserva todo, byte a byte.
    #[test]
    fn load_edit_save_reload_keeps_everything() {
        let profile = temp_profile("roundtrip");
        let id = {
            let mut d = NoteData::open(&profile).expect("abrir");
            let n = d.create("Prueba").expect("crear");
            assert!(d.save(&n.id, SAMPLE).expect("guardar"));
            assert_eq!(d.read(&n.id).as_deref(), Some(SAMPLE));
            // «Edición»: lo que mandaría el editor tras escribir al final.
            let edited = SAMPLE.replace("<p data-uuid=\"b2\"></p>", "<p data-uuid=\"b2\">añadido</p><p></p>");
            assert!(d.save(&n.id, &edited).expect("guardar edición"));
            assert_eq!(file_bytes(&d, &n.id), edited.as_bytes());
            n.id
        };
        // Otra sesión: lo guardado es exactamente lo editado, y el título sigue.
        let d = NoteData::open(&profile).expect("reabrir");
        let html = d.read(&id).expect("leer");
        assert!(html.starts_with("<h1 data-uuid=\"a1\">Título</h1>") && html.ends_with("<p data-uuid=\"b2\">añadido</p><p></p>"));
        assert_eq!(html.len(), SAMPLE.len() + "añadido".len() + "<p></p>".len());
        assert_eq!(d.get(&id).expect("nota").title, "Prueba");
        assert_eq!(d.list().len(), 1);
        let _ = std::fs::remove_dir_all(&profile);
    }

    /// Abrir una nota sin editarla (el editor devuelve lo mismo que cargó) no escribe nada: ni el fichero, ni la
    /// fecha de modificación, ni copia de seguridad.
    #[test]
    fn opening_without_editing_writes_nothing() {
        let profile = temp_profile("noop");
        let mut d = NoteData::open(&profile).expect("abrir");
        let n = d.create("").expect("crear");
        assert!(d.save(&n.id, SAMPLE).expect("guardar"));
        let before = d.get(&n.id).expect("nota");
        let meta = std::fs::metadata(&before.path).expect("metadatos");
        let bytes = file_bytes(&d, &n.id);
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let loaded = d.read(&n.id).expect("leer");
        assert!(!d.save(&n.id, &loaded).expect("guardar lo mismo"), "un guardado idéntico no debe escribir");
        let after = d.get(&n.id).expect("nota");
        assert_eq!(after.updated_at, before.updated_at);
        assert_eq!(std::fs::metadata(&after.path).expect("metadatos").modified().ok(), meta.modified().ok());
        assert_eq!(file_bytes(&d, &n.id), bytes);
        let _ = std::fs::remove_dir_all(&profile);
    }

    /// La primera escritura de la sesión deja una copia del contenido anterior; las siguientes, no.
    #[test]
    fn first_write_keeps_a_backup() {
        let profile = temp_profile("backup");
        let id = {
            let mut d = NoteData::open(&profile).expect("abrir");
            let n = d.create("x").expect("crear");
            d.save(&n.id, "<p>uno</p>").expect("guardar");
            n.id
        };
        let mut d = NoteData::open(&profile).expect("reabrir");
        d.save(&id, "<p>dos</p>").expect("guardar");
        d.save(&id, "<p>tres</p>").expect("guardar");
        let dir = profile.join("notes_backup").join(&id);
        let copies: Vec<_> = std::fs::read_dir(&dir).expect("carpeta de copias").flatten().collect();
        assert_eq!(copies.len(), 1);
        assert_eq!(std::fs::read_to_string(copies[0].path()).expect("copia"), "<p>uno</p>");
        // Borrar también deja copia del último contenido.
        d.delete(&id).expect("borrar");
        assert!(d.get(&id).is_none());
        assert_eq!(std::fs::read_dir(&dir).expect("carpeta").count(), 2);
        let _ = std::fs::remove_dir_all(&profile);
    }

    #[test]
    fn saving_to_a_missing_note_fails() {
        let profile = temp_profile("missing");
        let mut d = NoteData::open(&profile).expect("abrir");
        assert!(d.save("no-existe", "<p>x</p>").is_err());
        assert!(d.read("no-existe").is_none());
        assert!(d.list().is_empty());
        let _ = std::fs::remove_dir_all(&profile);
    }

    #[test]
    fn empty_note_is_dropped_on_switch_but_not_a_written_one() {
        let profile = temp_profile("empty");
        let mut d = NoteData::open(&profile).expect("abrir");
        let a = d.create("").expect("crear");
        let b = d.create("").expect("crear");
        d.save(&b.id, "<p>algo</p>").expect("guardar");
        assert!(d.delete_if_empty(&a.id));
        assert!(!d.delete_if_empty(&b.id));
        assert_eq!(d.list().len(), 1);
        let _ = std::fs::remove_dir_all(&profile);
    }

    /// Con las notas reales (copia de trabajo indicada en `SURF_NOTES_TEST_PROFILE`; si no está, se omite):
    /// leer y «guardar» lo leído no cambia ni un byte ni una fecha. Solo imprime recuentos.
    #[test]
    fn real_notes_survive_open_and_close() {
        let Some(src) = std::env::var_os("SURF_NOTES_TEST_PROFILE").map(PathBuf::from) else { return };
        let profile = temp_profile("real");
        let (from, to) = (src.join("sffs_backend"), profile.join("sffs_backend"));
        std::fs::create_dir_all(to.join("resources")).expect("carpeta");
        for e in std::fs::read_dir(&from).expect("origen").flatten().filter(|e| e.path().is_file()) {
            std::fs::copy(e.path(), to.join(e.file_name())).expect("copiar");
        }
        for e in std::fs::read_dir(from.join("resources")).expect("recursos").flatten() {
            std::fs::copy(e.path(), to.join("resources").join(e.file_name())).expect("copiar recurso");
        }
        let mut d = NoteData::open(&profile).expect("abrir");
        let notes = d.list();
        let mut checked = 0;
        for n in &notes {
            let Ok(before) = std::fs::read(&n.path) else { continue };
            let html = d.read(&n.id).expect("leer");
            assert_eq!(html.as_bytes(), &before[..]);
            assert!(!d.save(&n.id, &html).expect("guardar lo mismo"));
            assert_eq!(std::fs::read(&n.path).expect("releer"), before);
            assert_eq!(d.get(&n.id).expect("nota").updated_at, n.updated_at);
            checked += 1;
        }
        assert!(!profile.join("notes_backup").exists());
        println!("notas reales: {} listadas, {} comprobadas sin cambios", notes.len(), checked);
        let _ = std::fs::remove_dir_all(&profile);
    }

    #[test]
    fn relative_time_like_surf() {
        assert_eq!(relative_time(5), "just now");
        assert_eq!(relative_time(125), "2m ago");
        assert_eq!(relative_time(50 * 60), "1h ago");
        assert_eq!(relative_time(3 * 3600), "3h ago");
        assert_eq!(relative_time(30 * 3600), "1d ago");
        assert_eq!(relative_time(10 * 86400), "10d ago");
        assert_eq!(relative_time(61 * 86400), "2mo ago");
        assert_eq!(relative_time(400 * 86400), "1y ago");
    }
}

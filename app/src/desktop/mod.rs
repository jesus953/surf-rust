//! Escritorio de Surf (`#homescreen-wrapper`, spec/05-desktop.md): lo que se ve cuando no hay pestaña activa.
//! Fondo de pantalla + tarjetas en una rejilla de celdas de 50 px (hueco 10), que se arrastran, se redimensionan desde
//! la esquina inferior derecha y tienen menú contextual; menú propio en el fondo («Quitar fondo», «Restablecer
//! escritorio»), estado vacío y archivos soltados desde el sistema.
//!
//! Datos: el mismo JSON que exporta Surf de IndexedDB (`<perfil>/horizon-idb.json`, leído y escrito con
//! `surf_store::{load_desktops, save_desktops}` sin perder campos) y los recursos del almacén de Surf
//! (`<perfil>/sffs_backend`, `surf_store::Store`).
//!
//! Integración (ver ENTREGA.md): `App` guarda un `Desktop`, llama a `show` cuando está visible (en lugar de mostrar el
//! webview) y atiende los `DesktopEvent` que devuelve.
mod app;
pub mod card;
pub mod dialog;
pub mod media;
pub mod menu;
pub mod model;
pub mod source;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Color32, Id, Pos2, Rect, Sense, Vec2};
use surf_store::{DesktopBackground, DesktopItem, SavedState, Store};

use card::{CardLook, CardPaint, Pen, Xf};
use dialog::{Confirm, DialogOutcome};
use media::Media;
use menu::{ContextMenu, MenuItem, MenuOutcome};
use model::{Grid, CELL};
use source::{CardData, CardKind};

use crate::icons::Icons;
use crate::theme;

/// Relleno de `#homescreen-wrapper`: arriba 45.5 (1.5em + 1.75em de la barra de ventana), 21 a los lados y abajo; a
/// la izquierda, además, el ancho de la barra lateral si se ve.
pub fn homescreen_rect(full: Rect, sidebar_w: f32) -> Rect {
    Rect::from_min_max(pos2(full.left() + sidebar_w + 21.0, full.top() + 45.5), pos2(full.right() - 21.0, full.bottom() - 21.0))
}

/// Lo que el escritorio pide a la aplicación.
#[derive(Clone, Debug, PartialEq)]
pub enum DesktopEvent {
    /// Abrir una URL en una pestaña (`active = false`: en segundo plano). Enlaces, «Abrir fuente».
    OpenTab { url: String, active: bool },
    /// GANCHO: abrir un recurso que no es un enlace (imagen, archivo) en su visor de pestaña (`surf://resource/<id>`).
    OpenResource { id: String, path: Option<PathBuf>, active: bool },
    /// GANCHO: abrir una nota en el bloc de notas.
    OpenNote { id: String },
    /// GANCHO: mininavegador (`shift` + clic).
    MiniBrowser { id: String },
    /// GANCHO: panel de detalles del recurso (`alt` + clic).
    Details { id: String },
    /// GANCHO: chat con el recurso como contexto.
    UseInChat { id: String },
    /// GANCHO: abrir un contexto (tarjeta de contexto).
    OpenContext { id: String },
    /// GANCHO: reprocesar/actualizar el contenido del recurso.
    Reprocess { id: String },
    /// GANCHO: editar el título del recurso.
    EditTitle { id: String },
    /// El fondo del escritorio cambió: la aplicación debe recargar su fondo (`None` = sin fondo).
    /// `apply_wallpaper` deja el archivo en `<perfil>/wallpaper.<ext>`.
    Wallpaper(Option<PathBuf>),
    /// GANCHO: aviso (toast) del kit.
    Toast(String),
}

/// Colores que dependen del tema de la ventana.
#[derive(Clone, Copy)]
pub struct Look {
    pub dark: bool,
    /// `--contrast-color` (borde de la vista previa al soltar, estado vacío).
    pub contrast: Color32,
    /// Hay algo encima que se queda con los archivos soltados (el cajón de Mis cosas abierto).
    pub covered: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum Act {
    OpenTab,
    MiniBrowser,
    Details,
    AddToContext(String),
    CopyUrl,
    UseInChat,
    OpenSource,
    OpenInExplorer,
    SetBackground,
    EditTitle,
    Reprocess,
    Remove,
    OpenContext,
    RemoveBackground,
    ResetDesktop,
}

struct Drag {
    id: String,
    /// Arrastre en grupo (selección múltiple): las demás tarjetas seleccionadas con su celda de partida
    /// (id, columna, fila, ancho, alto). Vacío si se arrastra una sola.
    group: Vec<(String, i32, i32, i32, i32)>,
    /// Celda de partida de la tarjeta agarrada.
    from: (i32, i32),
    /// Ratón − esquina de la tarjeta al empezar.
    grab: Vec2,
    span: (i32, i32),
    target: (i32, i32),
    /// Posición animada de la vista previa (transición de 0.22 s).
    preview: Pos2,
    tilt: f32,
    tilt_dir: f32,
    last: Pos2,
    original: Rect,
}

pub struct Desktop {
    profile: PathBuf,
    json_path: PathBuf,
    state: Option<SavedState>,
    scope: String,
    store: Option<Store>,
    cards: HashMap<String, CardData>,
    media: Option<Media>,
    visible: bool,
    drag: Option<Drag>,
    resize: Option<String>,
    menu: Option<(ContextMenu<Act>, Option<String>)>,
    dialog: Option<Confirm<Act>>,
    dirty: Option<Instant>,
    events: Vec<DesktopEvent>,
    last_frame: Instant,
    /// Rejilla del último fotograma (para soltar una pestaña en la celda bajo el ratón; ver `contexts/`).
    last_grid: Option<Grid>,
    /// Generación de los datos de Mis cosas con la que se leyeron las tarjetas (ver `sync_data`).
    data_gen: u64,
    /// Selección múltiple (ids de tarjeta). No se guarda: es del momento, como en el Explorador.
    selected: std::collections::HashSet<String>,
    /// Rectángulo de selección en curso: esquina de partida y selección previa (Ctrl/Mayús la amplían).
    band: Option<(Pos2, std::collections::HashSet<String>)>,
    /// Lo último que se quitó del escritorio (en qué escritorio y las tarjetas tal cual), para Ctrl+Z.
    undo: Option<(String, Vec<DesktopItem>)>,
    /// Título que se está renombrando (doble clic en él, como Surf): tarjeta, recurso, texto, caja, primer fotograma.
    title_edit: Option<TitleEdit>,
    /// Clic en un título: se abre la tarjeta si no llega el segundo clic del doble clic (tarjeta, teclas, cuándo).
    title_click: Option<(String, egui::Modifiers, Instant)>,
}

struct TitleEdit {
    item: String,
    resource: String,
    text: String,
    rect: Rect,
    first: bool,
}

/// Ruta del JSON de escritorios y pestañas en el perfil de la aplicación (misma disposición que exporta Surf).
pub fn json_path(profile: &Path) -> PathBuf {
    profile.join("horizon-idb.json")
}

impl Desktop {
    pub fn new(profile: &Path) -> Self {
        Self {
            profile: profile.to_owned(),
            json_path: json_path(profile),
            state: None,
            scope: std::env::var("SURF_DESKTOP_SCOPE").unwrap_or_default(),
            store: None,
            cards: HashMap::new(),
            media: None,
            visible: std::env::var_os("SURF_DESKTOP").is_some(),
            drag: None,
            resize: None,
            menu: None,
            dialog: None,
            dirty: None,
            events: Vec::new(),
            last_frame: Instant::now(),
            last_grid: None,
            data_gen: 0,
            selected: Default::default(),
            band: None,
            undo: None,
            title_edit: None,
            title_click: None,
        }
    }

    pub fn visible(&self) -> bool {
        self.visible
    }

    /// Muestra el escritorio (clic en el nombre del contexto de la barra lateral).
    pub fn open(&mut self) {
        self.visible = true;
    }

    /// Lo oculta (al activar una pestaña). Cierra menús y diálogos y guarda lo pendiente.
    pub fn close(&mut self) {
        self.visible = false;
        self.selected.clear();
        self.band = None;
        self.menu = None;
        self.dialog = None;
        self.drag = None;
        self.resize = None;
        self.flush();
    }

    #[allow(dead_code)] // Gancho para el coordinador.
    /// GANCHO para los contextos: cambia el escritorio que se muestra (id del contexto o `$$default`).
    pub fn set_scope(&mut self, scope: &str) {
        if self.scope != scope {
            self.flush();
            self.scope = scope.to_owned();
            self.cards.clear();
            self.selected.clear();
            self.band = None;
        }
    }

    #[allow(dead_code)] // Gancho para el coordinador.
    /// Id del escritorio que se muestra.
    pub fn scope(&self) -> &str {
        &self.scope
    }

    #[allow(dead_code)] // Gancho para el coordinador.
    /// Fichero de la imagen de fondo del escritorio actual (para que la aplicación la use como fondo de ventana).
    pub fn background_file(&mut self) -> Option<PathBuf> {
        self.ensure_loaded();
        let id = self.state.as_ref()?.desktop(&self.scope)?.background_resource_id()?.to_owned();
        Some(self.store.as_ref()?.get_resource(&id).ok()??.path)
    }

    fn ensure_loaded(&mut self) {
        if self.state.is_some() {
            return;
        }
        if !self.json_path.is_file() {
            // Primera vez: copia el volcado indicado (p. ej. `run/import/horizon-idb.json`).
            if let Some(seed) = std::env::var_os("SURF_IDB_JSON").map(PathBuf::from).filter(|p| p.is_file()) {
                let _ = std::fs::copy(seed, &self.json_path);
            }
        }
        let state = load_or_set_aside(&self.json_path);
        if self.scope.is_empty() {
            let active = state.local_storage_str("active-surf-scope").map(|s| s.trim_matches('"').to_owned()).unwrap_or_default();
            self.scope = if active.is_empty() { "$$default".into() } else { active };
        }
        self.state = Some(state);
        // En un perfil recién creado aún no hay almacén: se crea (si no, lo soltado en el escritorio se perdía hasta
        // reiniciar).
        self.store = Store::open(&self.profile)
            .ok()
            .or_else(|| std::env::var_os("SURF_STORE_PROFILE").and_then(|p| Store::open_read_only(Path::new(&p)).ok()))
            .or_else(|| Store::open_or_create(&self.profile).ok());
    }

    /// Cajas de las tarjetas del escritorio a la vista si su `#homescreen` fuera `area` (miniatura del emergente del
    /// nombre del contexto, 01f).
    pub fn preview_boxes(&self, area: Rect) -> Vec<Rect> {
        let items = self.items();
        let grid = Grid::new(area, items);
        items.iter().map(|it| grid.item_rect(it)).collect()
    }

    fn items(&self) -> &[DesktopItem] {
        self.state.as_ref().and_then(|s| s.desktop(&self.scope)).map(|d| d.items.as_slice()).unwrap_or(&[])
    }

    fn desktop_mut(&mut self) -> Option<&mut surf_store::Desktop> {
        let scope = self.scope.clone();
        self.state.as_mut().map(|s| s.desktop_mut(&scope))
    }

    fn item_mut(&mut self, id: &str) -> Option<&mut DesktopItem> {
        self.desktop_mut()?.items.iter_mut().find(|i| i.id == id)
    }

    fn touch(&mut self) {
        if let Some(d) = self.desktop_mut() {
            d.updated_at = Some(surf_store::time::now_iso());
        }
        self.dirty = Some(Instant::now());
    }

    /// Guarda ya si hay cambios pendientes.
    pub fn flush(&mut self) {
        if self.dirty.take().is_some() {
            if let Some(s) = &self.state {
                let _ = surf_store::save_desktops(&self.json_path, s);
            }
        }
    }

    /// Datos de las tarjetas que aún no se han leído; quita las que apuntan a algo que ya no existe (como Surf).
    fn resolve_cards(&mut self) {
        let todo: Vec<DesktopItem> = self.items().iter().filter(|i| !self.cards.contains_key(&i.id)).cloned().collect();
        if todo.is_empty() {
            return;
        }
        let mut missing = Vec::new();
        for it in todo {
            let data = match (&it.resource_id, &it.space_id) {
                (Some(r), _) => source::resource_card(self.store.as_ref(), r),
                (None, Some(s)) => source::space_card(self.store.as_ref(), s),
                _ => source::resource_card(None, ""),
            };
            if data.kind == CardKind::Missing {
                missing.push(it.id.clone());
            }
            self.cards.insert(it.id.clone(), data);
        }
        if !missing.is_empty() {
            if let Some(d) = self.desktop_mut() {
                d.items.retain(|i| !missing.contains(&i.id));
            }
            self.touch();
        }
    }

    /// Añade una tarjeta de recurso (en la celda libre más cercana a `at`, o la primera libre).
    pub fn add_resource(&mut self, resource_id: &str, span: (i32, i32), at: Option<Pos2>, grid: Option<&Grid>) {
        self.ensure_loaded();
        // Sin rejilla explícita (p. ej. arrastre desde Mis cosas), la del último fotograma: cae bajo el ratón.
        let last = if grid.is_none() { self.last_grid.clone() } else { None };
        let (c, r) = self.free_cell(span, at, grid.or(last.as_ref()));
        let item = DesktopItem {
            id: Store::new_id(),
            visible: false,
            x: c as i64 + 1,
            y: r as i64 + 1,
            width: span.0 as i64,
            height: span.1 as i64,
            z: model::now_ms(),
            item_type: "resource".into(),
            resource_id: Some(resource_id.to_owned()),
            space_id: None,
            extra: Default::default(),
        };
        if let Some(d) = self.desktop_mut() {
            d.items.push(item);
        }
        self.touch();
    }

    /// Recurso que ya existe (arrastrado desde Mis cosas): las imágenes con su proporción, como al soltarlas desde el
    /// Explorador; lo demás, 4×3.
    pub fn add_existing(&mut self, resource_id: &str, at: Option<Pos2>) {
        self.ensure_loaded();
        let image = self.store.as_ref().and_then(|s| s.get_resource(resource_id).ok().flatten()).filter(|r| r.resource_type.starts_with("image/"));
        let span = image.and_then(|r| std::fs::read(&r.path).ok()).map(|b| image_span(&b)).unwrap_or((4, 3));
        self.add_resource(resource_id, span, at, None);
    }

    #[allow(dead_code)] // Gancho para el coordinador.
    /// GANCHO (arrastrar una pestaña al escritorio): guarda la página como enlace y pone su tarjeta.
    pub fn add_link(&mut self, url: &str, title: &str, at: Option<Pos2>) -> bool {
        self.ensure_loaded();
        let Some(store) = &self.store else { return false };
        let id = match store.find_by_url(url).ok().and_then(|v| v.into_iter().next()) {
            Some(r) => r.id,
            None => {
                let data = serde_json::json!({ "title": title, "url": url }).to_string().into_bytes();
                let new = surf_store::NewResource {
                    resource_type: surf_store::resource_type::LINK.into(),
                    name: title.into(),
                    source_uri: url.into(),
                    tags: vec![("savedWithAction".into(), "drag/browser".into()), ("canonicalUrl".into(), url.into())],
                    data: Some(data),
                    ..Default::default()
                };
                match store.create_resource(&new) {
                    Ok(r) => r.id,
                    Err(_) => return false,
                }
            }
        };
        let grid = self.last_grid.clone();
        self.add_resource(&id, (4, 3), at, grid.as_ref());
        true
    }

    /// Quita tarjetas del escritorio (los recursos siguen en Mis cosas) y las guarda para poder deshacerlo con
    /// Ctrl+Z. Devuelve cuántas quitó.
    pub fn remove_items(&mut self, ids: &[String]) -> usize {
        self.ensure_loaded();
        let scope = self.scope.clone();
        let Some(d) = self.desktop_mut() else { return 0 };
        let removed: Vec<DesktopItem> = d.items.iter().filter(|i| ids.contains(&i.id)).cloned().collect();
        if removed.is_empty() {
            return 0;
        }
        d.items.retain(|i| !ids.contains(&i.id));
        for id in ids {
            self.cards.remove(id);
            self.selected.remove(id);
        }
        let n = removed.len();
        self.undo = Some((scope, removed));
        self.touch();
        n
    }

    /// Ctrl+Z: vuelve a poner lo último que se quitó (en su sitio y con su tamaño). `false` si no había nada.
    pub fn undo_remove(&mut self) -> bool {
        let Some((scope, items)) = self.undo.take() else { return false };
        if scope != self.scope {
            self.undo = Some((scope, items));
            return false;
        }
        let Some(d) = self.desktop_mut() else { return false };
        for it in items {
            if !d.items.iter().any(|i| i.id == it.id) {
                d.items.push(it);
            }
        }
        self.touch();
        true
    }

    /// Tarjetas seleccionadas (para pruebas y para el gancho de la aplicación).
    #[allow(dead_code)]
    pub fn selection(&self) -> Vec<String> {
        let mut v: Vec<String> = self.selected.iter().cloned().collect();
        v.sort();
        v
    }

    /// Los datos de Mis cosas cambiaron (borrar, renombrar, guardar…): las tarjetas se vuelven a leer, y las de recursos
    /// borrados se quitan del escritorio (lo mismo que hace Surf al montarlo), en vez de quedarse pintadas hasta
    /// reiniciar apuntando a algo que ya no existe.
    pub fn sync_data(&mut self, gen: u64) {
        if gen != self.data_gen {
            self.data_gen = gen;
            self.cards.clear();
        }
    }

    /// GANCHO de `contexts/`: el estado guardado entero (escritorios, pestañas y `localStorage`), para que las
    /// pestañas y el contexto activo se escriban en el mismo `horizon-idb.json` que los escritorios.
    pub fn saved_state_mut(&mut self) -> Option<&mut SavedState> {
        self.ensure_loaded();
        self.state.as_mut()
    }

    /// GANCHO de `contexts/`: hay cambios que guardar (los escribe `flush`).
    pub fn mark_dirty(&mut self) {
        self.dirty = Some(Instant::now());
    }

    /// GANCHO de `contexts/`: fondo declarado del escritorio `scope` → `Some(fichero si existe)`; `None` si no tiene.
    pub fn background_of(&mut self, scope: &str) -> Option<Option<PathBuf>> {
        self.ensure_loaded();
        let id = self.state.as_ref()?.desktop(scope)?.background_resource_id()?.to_owned();
        Some(self.store.as_ref().and_then(|s| s.get_resource(&id).ok().flatten()).map(|r| r.path).filter(|p| p.is_file()))
    }

    /// Paleta guardada con el fondo de ese escritorio.
    pub fn palette_for(&mut self, scope: &str) -> Option<Vec<[u8; 3]>> {
        self.ensure_loaded();
        self.state.as_ref()?.desktop(scope)?.background_image.as_ref()?.color_palette().map(<[_]>::to_vec)
    }

    /// GANCHO de `contexts/`: ¿algún escritorio tiene fondo propio?
    pub fn any_background(&mut self) -> bool {
        self.ensure_loaded();
        self.state.as_ref().is_some_and(|s| s.desktops.iter().any(|d| d.background_resource_id().is_some()))
    }

    /// Archivo soltado desde el sistema: nuevo recurso con sus bytes y su tarjeta.
    pub fn add_file(&mut self, path: &Path, at: Option<Pos2>, grid: Option<&Grid>) -> bool {
        self.ensure_loaded();
        let Some(store) = &self.store else { return false };
        let Ok(bytes) = std::fs::read(path) else { return false };
        let mime = source::mime_of(path);
        let span = if mime.starts_with("image/") { image_span(&bytes) } else { (3, 3) };
        let new = surf_store::NewResource {
            resource_type: mime,
            name: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            tags: vec![("savedWithAction".into(), "drag/local".into())],
            data: Some(bytes),
            ..Default::default()
        };
        let Ok(r) = store.create_resource(&new) else { return false };
        self.add_resource(&r.id, span, at, grid);
        true
    }

    fn free_cell(&self, span: (i32, i32), at: Option<Pos2>, grid: Option<&Grid>) -> (i32, i32) {
        let items = self.items();
        let occupied = |c: i32, r: i32| {
            items.iter().any(|i| {
                let (ic, ir, iw, ih) = (model::col(i), model::row(i), model::span_w(i), model::span_h(i));
                c < ic + iw && ic < c + span.0 && r < ir + ih && ir < r + span.1
            })
        };
        if let (Some(p), Some(g)) = (at, grid) {
            let (c, r) = g.snap(p - vec2(span.0 as f32 * CELL / 2.0, span.1 as f32 * CELL / 2.0), span.0, span.1);
            return (c, r);
        }
        let cols = grid.map(|g| g.cols).unwrap_or(30);
        for r in 0..200 {
            for c in 0..(cols - span.0 + 1).max(1) {
                if !occupied(c, r) {
                    return (c, r);
                }
            }
        }
        (0, 0)
    }

    /// Pinta el escritorio en `area` (caja de `#homescreen`, ver `homescreen_rect`) y atiende el ratón. `region` es la
    /// zona que tapa el escritorio (ventana menos la botonera): ahí el clic derecho abre el menú del fondo.
    pub fn show(&mut self, ui: &mut egui::Ui, area: Rect, region: Rect, icons: &mut Icons, look: Look) -> Vec<DesktopEvent> {
        let ctx = ui.ctx().clone();
        self.ensure_loaded();
        self.resolve_cards();
        let mut media = self.media.take().unwrap_or_else(|| Media::new(&self.profile, &ctx));
        media.poll(&ctx);
        let dt = self.last_frame.elapsed().as_secs_f32().min(0.1);
        self.last_frame = Instant::now();

        let items: Vec<DesktopItem> = self.items().to_vec();
        let grid = Grid::new(area, &items);
        self.last_grid = Some(grid.clone());
        // Orden de apilado: `z-index` y, a igualdad, el del documento.
        let mut order: Vec<usize> = (0..items.len()).collect();
        order.sort_by_key(|&i| (model::z_index(&items[i]), i));

        let painter = ui.painter_at(region);
        let modal = self.menu.is_some() || self.dialog.is_some();

        // Fondo: el menú «Quitar fondo / Restablecer escritorio».
        let bg = ui.interact(region, Id::unique("desk-bg"), Sense::click_and_drag());
        if bg.secondary_clicked() && !modal {
            if let Some(p) = bg.interact_pointer_pos() {
                let list = vec![
                    MenuItem::new("ctx-close", crate::i18n::tr("Quitar fondo"), Act::RemoveBackground).danger(),
                    MenuItem::new("ctx-trash", crate::i18n::tr("Restablecer escritorio"), Act::ResetDesktop).danger(),
                ];
                self.menu = Some((ContextMenu::new(p, list), None));
            }
        }

        // Estado vacío.
        if items.is_empty() {
            paint_empty_state(&painter, area, look);
        }

        let pointer = ctx.input(|i| i.pointer.latest_pos());
        let mods = ctx.input(|i| i.modifiers);
        let menu_target = self.menu.as_ref().and_then(|(_, t)| t.clone());
        let mut loading = false;
        let mut clicked: Option<(String, egui::Modifiers, bool)> = None;
        let mut context: Option<(String, Pos2)> = None;
        let mut drag_start: Option<(String, Pos2, Rect)> = None;
        let mut resize_start: Option<String> = None;
        let mut bump: Option<String> = None;
        let mut toggle: Option<String> = None;
        let mut rects: Vec<(String, Rect)> = Vec::with_capacity(items.len());
        let group_ids: Vec<String> = self.drag.as_ref().map(|d| d.group.iter().map(|g| g.0.clone()).collect()).unwrap_or_default();
        let double_delay = ctx.options(|o| o.input_options.max_double_click_delay);
        let mut start_edit: Option<(String, String, String, Rect)> = None;
        let editing_id = self.title_edit.as_ref().map(|e| e.item.clone());

        for &i in &order {
            let it = &items[i];
            let rect = grid.item_rect(it);
            let id = Id::unique(("desk-card", &it.id));
            let resp = ui.interact(rect, id, Sense::click_and_drag());
            let hr = card::handle_rect(rect);
            let hresp = ui.interact(hr, id.with("handle"), Sense::drag());
            rects.push((it.id.clone(), rect));
            let dragging_this = self.drag.as_ref().is_some_and(|d| d.id == it.id) || group_ids.contains(&it.id);
            let resizing_this = self.resize.as_deref() == Some(it.id.as_str());
            let hovered = !modal && self.drag.is_none() && self.resize.is_none() && (resp.hovered() || hresp.hovered());
            let hover_t = ctx.animate_bool_with_time(id.with("hov"), hovered || menu_target.as_deref() == Some(it.id.as_str()) || resizing_this, 0.125);
            let Some(data) = self.cards.get(&it.id) else { continue };
            let pen = Pen { p: &painter, xf: Xf::none(if dragging_this { 0.4 } else { 1.0 }) };
            let paint = CardPaint { rect, data, look: CardLook { dark: look.dark }, hover: if dragging_this { 0.0 } else { hover_t } };
            let (l, title_rect) = card::paint_card(&pen, icons, &mut media, &paint);
            loading |= l;
            // Doble clic en el título: renombrar (Surf: el `h1` pasa a `contenteditable`).
            let on_title = |q: Option<Pos2>| title_rect.zip(q).is_some_and(|(t, q)| t.expand2(vec2(2.0, 3.0)).contains(q));
            if !modal && resp.double_clicked() && on_title(resp.interact_pointer_pos()) {
                if let (Some(t), Some(rid)) = (title_rect, data.resource_id.clone()) {
                    start_edit = Some((it.id.clone(), rid, data.title.clone(), t));
                }
            }
            let editing_this = editing_id.as_deref() == Some(it.id.as_str());
            if self.selected.contains(&it.id) {
                // Seleccionada: el mismo anillo que en Mis cosas (`outline: 3px solid rgba(0,123,255,.4)`).
                card::paint_selected(&painter, rect, if dragging_this { 0.4 } else { 1.0 });
            }
            // Tirador: invisible hasta pasar por encima (gris #8c8c8c); al redimensionar, #464646.
            let h_on = !modal && self.drag.is_none() && (hresp.hovered() || resizing_this);
            let h_t = ctx.animate_bool_with_time(id.with("hdl"), h_on, 0.15);
            if h_t > 0.0 {
                let c = if resizing_this { Color32::from_gray(70) } else { Color32::from_gray(140) };
                card::paint_handle(&painter, icons, rect, c.gamma_multiply(h_t));
            }
            if hresp.hovered() || resizing_this {
                ctx.set_cursor_icon(egui::CursorIcon::ResizeNwSe);
            }
            if modal {
                continue;
            }
            if editing_this || start_edit.as_ref().is_some_and(|s| s.0 == it.id) {
                continue;
            }
            if hresp.drag_started() {
                resize_start = Some(it.id.clone());
            } else if resp.drag_started_by(egui::PointerButton::Primary) {
                if let Some(p) = resp.interact_pointer_pos() {
                    drag_start = Some((it.id.clone(), p, rect));
                }
            }
            if resp.clicked() && (mods.command || mods.shift) && !self.selected.is_empty() {
                // Con algo ya seleccionado, Ctrl/Mayús + clic añade o quita la tarjeta. Sin selección mandan los atajos
                // de Surf: Ctrl abre en segundo plano y Mayús en el mininavegador.
                toggle = Some(it.id.clone());
            } else if resp.clicked() && on_title(resp.interact_pointer_pos()) && !(mods.command || mods.shift || mods.alt) {
                // En el título, el clic espera por si es un doble clic (renombrar) antes de abrir la tarjeta.
                self.title_click = Some((it.id.clone(), mods, Instant::now()));
                bump = Some(it.id.clone());
            } else if resp.clicked() {
                clicked = Some((it.id.clone(), mods, false));
                bump = Some(it.id.clone());
            } else if resp.middle_clicked() {
                clicked = Some((it.id.clone(), mods, true));
            }
            if resp.secondary_clicked() {
                if let Some(p) = resp.interact_pointer_pos() {
                    context = Some((it.id.clone(), p));
                }
            }
        }
        media.end_frame();
        if loading {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        if let Some((item, resource, text, rect)) = start_edit {
            self.title_click = None;
            self.title_edit = Some(TitleEdit { item, resource, text, rect, first: true });
        }
        // Clic en un título sin segundo clic a tiempo: se abre la tarjeta como cualquier clic.
        if let Some((id, m, at)) = self.title_click.clone() {
            if self.title_edit.is_some() {
                self.title_click = None;
            } else if at.elapsed().as_secs_f64() >= double_delay {
                self.title_click = None;
                if clicked.is_none() {
                    clicked = Some((id, m, false));
                }
            } else {
                ctx.request_repaint_after(Duration::from_secs_f64(double_delay) - at.elapsed());
            }
        }
        self.title_edit_ui(ui, &ctx, look.dark);

        // Empezar a arrastrar / redimensionar.
        if let Some(id) = resize_start {
            // El tirador para el `mousedown` (stopImmediatePropagation): la tarjeta no sube al frente (14d).
            self.resize = Some(id);
        } else if let Some((id, p, rect)) = drag_start {
            let it = items.iter().find(|i| i.id == id);
            let span = it.map(|i| (model::span_w(i), model::span_h(i))).unwrap_or((1, 1));
            let target = grid.snap(rect.min, span.0, span.1);
            // Agarrar una tarjeta seleccionada arrastra toda la selección; agarrar otra la deja sola.
            let group: Vec<(String, i32, i32, i32, i32)> = if self.selected.contains(&id) && self.selected.len() > 1 {
                items.iter().filter(|i| i.id != id && self.selected.contains(&i.id)).map(|i| (i.id.clone(), model::col(i), model::row(i), model::span_w(i), model::span_h(i))).collect()
            } else {
                self.selected.clear();
                Vec::new()
            };
            let from = it.map(|i| (model::col(i), model::row(i))).unwrap_or(target);
            self.drag = Some(Drag { id: id.clone(), group, from, grab: p - rect.min, span, target, preview: grid.ideal_rect(target.0, target.1, span.0, span.1).min, tilt: 0.0, tilt_dir: 0.0, last: p, original: rect });
            bump = Some(id);
        }
        if let Some(id) = bump {
            if let Some(it) = self.item_mut(&id) {
                it.z = model::now_ms();
            }
            self.touch();
        }

        // Redimensionar en vivo, ajustando a la rejilla (Surf: `cellAtXY(x − 25, y − 25)`).
        if let Some(id) = self.resize.clone() {
            let down = ctx.input(|i| i.pointer.primary_down());
            if let (true, Some(p)) = (down, pointer) {
                let (cx, cy) = grid.cell_at(p - vec2(CELL / 2.0, CELL / 2.0));
                if let Some(it) = self.item_mut(&id) {
                    let (x, y) = (it.x.max(1), it.y.max(1));
                    let (w, h) = ((cx - x + 1).max(1), (cy - y + 1).max(1));
                    if (w, h) != (it.width, it.height) {
                        it.width = w;
                        it.height = h;
                    }
                }
            } else {
                self.resize = None;
                self.touch();
            }
        }

        // Arrastrar: la tarjeta original queda al 40 %, una copia girada sigue al ratón y un recuadro discontinuo
        // marca dónde caerá.
        if let Some(mut d) = self.drag.take() {
            let down = ctx.input(|i| i.pointer.primary_down());
            if let Some(p) = pointer {
                let top_left = p - d.grab;
                d.target = grid.snap(top_left, d.span.0, d.span.1);
                let dx = p.x - d.last.x;
                if dx.abs() > 0.5 {
                    d.tilt_dir = dx.signum();
                }
                d.last = p;
            }
            let goal = grid.ideal_rect(d.target.0, d.target.1, d.span.0, d.span.1);
            let k = 1.0 - (-dt / 0.06).exp();
            d.preview += (goal.min - d.preview) * k;
            let want = d.tilt_dir * 10f32.to_radians();
            d.tilt += (want - d.tilt) * (1.0 - (-dt / 0.08).exp());
            let preview = Rect::from_min_size(d.preview, goal.size());
            card::paint_drop_preview(&painter, preview, look.contrast);
            // Grupo: un recuadro por tarjeta, con el mismo desplazamiento (limitado para que el grupo entero quepa).
            let delta = model::group_delta(d.from, d.target, d.span, &d.group, grid.cols, grid.rows());
            for (_, c, r, w, h) in &d.group {
                let g = grid.ideal_rect(c + delta.0, r + delta.1, *w, *h);
                card::paint_drop_preview(&painter, g.translate(d.preview - goal.min), look.contrast);
            }
            if (goal.min - d.preview).length() > 0.3 || (want - d.tilt).abs() > 0.002 {
                ctx.request_repaint();
            }
            if down {
                // Copia flotante, por encima de todo (también de la barra lateral).
                if let (Some(p), Some(data)) = (pointer, self.cards.get(&d.id)) {
                    let rect = Rect::from_min_size(p - d.grab, d.original.size());
                    let layer = egui::LayerId::new(egui::Order::Tooltip, Id::unique("desk-drag-ghost"));
                    let gp = ctx.layer_painter(layer);
                    let pen = Pen { p: &gp, xf: Xf { center: rect.center(), angle: d.tilt, alpha: 0.9 } };
                    let paint = CardPaint { rect, data, look: CardLook { dark: look.dark }, hover: 0.0 };
                    card::paint_card(&pen, icons, &mut media, &paint);
                    if !d.group.is_empty() {
                        card::paint_count_badge(&gp, rect, d.group.len() + 1);
                    }
                }
                self.drag = Some(d);
            } else {
                // Soltar: la tarjeta pasa a la celda marcada (y el grupo, con el mismo desplazamiento).
                let delta = model::group_delta(d.from, d.target, d.span, &d.group, grid.cols, grid.rows());
                let (c, r) = (d.from.0 + delta.0, d.from.1 + delta.1);
                let z = model::now_ms();
                if let Some(it) = self.item_mut(&d.id) {
                    it.x = c as i64 + 1;
                    it.y = r as i64 + 1;
                    it.z = z;
                }
                for (gid, gc, gr, _, _) in &d.group {
                    if let Some(it) = self.item_mut(gid) {
                        it.x = (gc + delta.0) as i64 + 1;
                        it.y = (gr + delta.1) as i64 + 1;
                        it.z = z;
                    }
                }
                self.touch();
            }
        }

        let plain_click = clicked.is_some();
        // Clic: abrir (pestaña activa; Ctrl o botón central → en segundo plano; Mayús → mininavegador; Alt → detalles).
        if let Some((id, m, middle)) = clicked {
            if m.shift {
                self.emit_for(&id, |rid, _| DesktopEvent::MiniBrowser { id: rid });
            } else if m.alt {
                self.emit_for(&id, |rid, _| DesktopEvent::Details { id: rid });
            } else {
                self.open_card(&id, !(middle || m.ctrl || m.command));
            }
        }
        if let Some(id) = toggle {
            if !self.selected.remove(&id) {
                self.selected.insert(id);
            }
        }
        if plain_click {
            self.selected.clear();
        }
        // Rectángulo de selección: arrastrar sobre el fondo vacío. Con Ctrl/Mayús se suma a la selección que había.
        if !modal && !look.covered {
            if bg.drag_started_by(egui::PointerButton::Primary) {
                // Desde donde se pulsó (el arrastre se reconoce unos píxeles después).
                if let Some(p) = ctx.input(|i| i.pointer.press_origin()).or(bg.interact_pointer_pos()) {
                    let base = if mods.command || mods.shift { self.selected.clone() } else { Default::default() };
                    self.band = Some((p, base));
                }
            } else if bg.clicked() && !(mods.command || mods.shift) {
                self.selected.clear();
            }
        }
        if let Some((start, base)) = self.band.clone() {
            let down = ctx.input(|i| i.pointer.primary_down());
            if let Some(p) = pointer {
                let band = Rect::from_two_pos(start, p);
                let mut sel = base;
                sel.extend(model::band_hits(&rects, band));
                self.selected = sel;
                let lp = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::unique("desk-band")));
                lp.rect_filled(band, 4.0, Color32::from_rgba_unmultiplied(0, 123, 255, 20));
                lp.rect_stroke(band, 4.0, egui::Stroke::new(1.0, Color32::from_rgba_unmultiplied(0, 123, 255, 140)), egui::StrokeKind::Inside);
                ctx.request_repaint();
            }
            if !down {
                self.band = None;
            }
        }
        // Teclado (solo si nadie más lo quiere: campo de texto, menú, cajón de Mis cosas encima).
        if !modal && !look.covered && !ctx.egui_wants_keyboard_input() {
            // Los atajos miran los modificadores de la propia tecla (`consume_key`), no el estado global.
            let (esc, del, all, undo) = ctx.input_mut(|i| {
                (
                    i.key_pressed(egui::Key::Escape),
                    i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace),
                    i.consume_key(egui::Modifiers::COMMAND, egui::Key::A),
                    i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z),
                )
            });
            if esc {
                self.selected.clear();
                self.band = None;
            }
            if all {
                self.selected = items.iter().map(|i| i.id.clone()).collect();
            }
            if del && !self.selected.is_empty() {
                let ids: Vec<String> = self.selected.iter().cloned().collect();
                let n = self.remove_items(&ids);
                self.events.push(DesktopEvent::Toast(removed_text(n)));
            }
            if undo && self.undo_remove() {
                self.events.push(DesktopEvent::Toast(crate::i18n::tr("Tarjetas devueltas al escritorio").into()));
            }
        }
        if let Some((id, p)) = context {
            // Clic derecho fuera de la selección: la selección se queda solo con esa tarjeta.
            if !self.selected.contains(&id) {
                self.selected.clear();
            }
            let items = self.card_menu(&id);
            self.menu = Some((ContextMenu::new(p, items), Some(id)));
        }

        // Archivos soltados desde el sistema.
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| p.is_file()).collect());
        // Solo si caen sobre el escritorio: no sobre la barra lateral (la pila de Mis cosas los guarda ella) ni con el
        // cajón de Mis cosas abierto encima (los guarda el cajón). Si no, el mismo archivo se guardaba dos veces.
        let on_desk = pointer.is_none_or(|p| region.contains(p));
        if !dropped.is_empty() && !modal && !look.covered && on_desk {
            for (n, path) in dropped.iter().enumerate() {
                let at = pointer.map(|p| p + vec2(n as f32 * 60.0, 0.0));
                self.add_file(path, at, Some(&grid));
            }
            self.resolve_cards();
        }

        // Menú contextual y diálogo (por encima de todo).
        let screen = ctx.content_rect();
        if let Some((mut m, target)) = self.menu.take() {
            match m.show(&ctx, icons, look.dark, screen) {
                MenuOutcome::Open => self.menu = Some((m, target)),
                MenuOutcome::Closed => {}
                MenuOutcome::Picked(a) => self.act(a, target.as_deref(), &ctx),
            }
        }
        if let Some(mut d) = self.dialog.take() {
            match d.show(&ctx, screen, icons, look.dark) {
                DialogOutcome::Open => self.dialog = Some(d),
                DialogOutcome::Cancel => {}
                DialogOutcome::Confirm => self.confirmed(d.action),
            }
        }

        if let Some(t) = self.dirty {
            if t.elapsed() >= Duration::from_millis(600) && self.drag.is_none() && self.resize.is_none() {
                self.flush();
            } else {
                ctx.request_repaint_after(Duration::from_millis(650));
            }
        }
        self.media = Some(media);
        std::mem::take(&mut self.events)
    }

    fn emit_for(&mut self, item_id: &str, f: impl Fn(String, &CardData) -> DesktopEvent) {
        if let Some(d) = self.cards.get(item_id) {
            if let Some(rid) = d.resource_id.clone().or(d.space_id.clone()) {
                let ev = f(rid, d);
                self.events.push(ev);
            }
        }
    }

    /// Renombrar el título de una tarjeta en el sitio: campo con la letra del título sobre el fondo de la tarjeta.
    /// Intro o clic fuera guardan (el nombre del recurso en Mis cosas, el mismo que «Editar título»); Escape cancela.
    fn title_edit_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, dark: bool) {
        let Some(mut e) = self.title_edit.take() else { return };
        let bg = if dark { Color32::from_rgb(30, 33, 40) } else { Color32::WHITE };
        let fg = if dark { Color32::WHITE } else { Color32::from_rgb(3, 7, 18) };
        let r = e.rect.expand2(vec2(4.0, 3.0));
        ui.painter().rect_filled(r, 5.0, bg);
        ui.painter().rect_stroke(r, 5.0, egui::Stroke::new(1.0, Color32::from_rgba_unmultiplied(36, 151, 233, 160)), egui::StrokeKind::Outside);
        let id = Id::unique(("desk-title-edit", &e.item));
        let te = egui::TextEdit::singleline(&mut e.text).id(id).frame(egui::Frame::NONE).font(crate::theme::snpro(card::TITLE_SIZE)).text_color(fg).hint_text(crate::i18n::tr("Sin título")).desired_width(e.rect.width());
        let resp = ui.put(e.rect, te);
        if std::mem::take(&mut e.first) {
            resp.request_focus();
            // Todo seleccionado, como al empezar a renombrar en Surf.
            if let Some(mut st) = egui::TextEdit::load_state(ctx, id) {
                let n = e.text.chars().count();
                st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(n))));
                st.store(ctx, id);
            }
            self.title_edit = Some(e);
            return;
        }
        let (enter, esc) = ctx.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
        if esc {
            return;
        }
        if enter || resp.lost_focus() {
            let name = e.text.trim().to_owned();
            if !name.is_empty() {
                if let Some(store) = self.store.as_ref() {
                    if store.rename_resource(&e.resource, &name).is_ok() {
                        if let Some(c) = self.cards.get_mut(&e.item) {
                            c.title = name;
                        }
                    }
                }
            }
            return;
        }
        self.title_edit = Some(e);
    }

    fn open_card(&mut self, item_id: &str, active: bool) {
        let Some(d) = self.cards.get(item_id) else { return };
        let ev = match d.kind {
            CardKind::Link => match &d.url {
                Some(u) => DesktopEvent::OpenTab { url: u.clone(), active },
                None => return,
            },
            CardKind::Note => DesktopEvent::OpenNote { id: d.resource_id.clone().unwrap_or_default() },
            CardKind::Context => DesktopEvent::OpenContext { id: d.space_id.clone().unwrap_or_default() },
            CardKind::Image | CardKind::File => DesktopEvent::OpenResource { id: d.resource_id.clone().unwrap_or_default(), path: d.path.clone(), active },
            CardKind::Missing | CardKind::Unknown => return,
        };
        self.events.push(ev);
    }

    /// Menú de una tarjeta, como `resource-preview` de Surf con `origin = "homescreen"`.
    fn card_menu(&mut self, item_id: &str) -> Vec<MenuItem<Act>> {
        let Some(d) = self.cards.get(item_id).cloned() else { return Vec::new() };
        if d.kind == CardKind::Context {
            return vec![MenuItem::new("ctx-open-tab", crate::i18n::tr("Abrir contexto"), Act::OpenContext), MenuItem::sep(), MenuItem::new("ctx-trash", &self.remove_label(item_id), Act::Remove).danger()];
        }
        let mut v = vec![
            MenuItem::new("ctx-open-tab", crate::i18n::tr("Abrir como pestaña"), Act::OpenTab).tag(""),
            // En el escritorio Mayús + clic selecciona (selección múltiple), así que aquí no lleva atajo.
            MenuItem::new("ctx-mini-browser", crate::i18n::tr("Mininavegador"), Act::MiniBrowser),
            MenuItem::new("ctx-details", crate::i18n::tr("Ver detalles"), Act::Details).tag("alt +"),
            MenuItem::sep(),
        ];
        let spaces = source::spaces(self.store.as_ref());
        if !spaces.is_empty() {
            let sub = spaces.into_iter().map(|(id, name, emoji)| MenuItem::new("ctx-plus", &if emoji.is_empty() { name } else { format!("{emoji} {name}") }, Act::AddToContext(id))).collect();
            v.push(MenuItem::submenu("ctx-plus", crate::i18n::tr("Añadir al contexto"), sub).with_search());
            v.push(MenuItem::sep());
        }
        if d.copy_url.is_some() {
            v.push(MenuItem::new("ctx-copy", crate::i18n::tr("Copiar URL"), Act::CopyUrl));
        }
        v.push(MenuItem::new("ctx-chat", crate::i18n::tr("Usar en el chat"), Act::UseInChat));
        // «Abrir fuente»: el origen es una página distinta del propio recurso (imágenes y archivos descargados).
        let source_differs = d.copy_url.as_ref().is_some_and(|u| u.starts_with("http")) && d.kind != CardKind::Link;
        if source_differs {
            v.push(MenuItem::sep());
            v.push(MenuItem::new("ctx-link", crate::i18n::tr("Abrir fuente"), Act::OpenSource));
        }
        // Archivos y tipos que no son de Surf (imágenes incluidas): «Abrir en el Explorador».
        if !d.resource_type.starts_with("application/vnd.space.") {
            v.push(MenuItem::new("search", crate::i18n::tr("Abrir en el Explorador"), Act::OpenInExplorer));
        }
        if d.is_image() {
            v.push(MenuItem::new("ctx-image", crate::i18n::tr("Poner como fondo"), Act::SetBackground));
        }
        v.push(MenuItem::sep());
        if d.is_image() {
            v.push(MenuItem::submenu("ctx-image", crate::i18n::tr("Usar imagen como"), vec![MenuItem::new("ctx-rectangle", crate::i18n::tr("Fondo del contexto"), Act::SetBackground)]));
        }
        if matches!(d.kind, CardKind::Link | CardKind::Note | CardKind::File) {
            v.push(MenuItem::new("ctx-edit", if d.title.is_empty() { crate::i18n::tr("Añadir título") } else { crate::i18n::tr("Editar título") }, Act::EditTitle));
        }
        let post = d.resource_type.starts_with("application/vnd.space.post") || d.resource_type == surf_store::resource_type::ARTICLE || d.resource_type == surf_store::resource_type::LINK;
        if post {
            v.push(MenuItem::new("ctx-reload", crate::i18n::tr("Actualizar contenido"), Act::Reprocess));
        } else if d.is_image() || d.resource_type == "application/pdf" {
            v.push(MenuItem::new("ctx-reload", crate::i18n::tr("Reprocesar contenido"), Act::Reprocess));
        }
        v.push(MenuItem::new("ctx-trash", &self.remove_label(item_id), Act::Remove).danger());
        v
    }

    /// «Quitar del escritorio», con el número de tarjetas si la acción va a toda una selección.
    fn remove_label(&self, item_id: &str) -> String {
        let n = if self.selected.contains(item_id) { self.selected.len() } else { 1 };
        if n > 1 {
            format!("{} ({n})", crate::i18n::tr("Quitar del escritorio"))
        } else {
            crate::i18n::tr("Quitar del escritorio").to_owned()
        }
    }

    fn act(&mut self, a: Act, target: Option<&str>, ctx: &egui::Context) {
        let card = target.and_then(|t| self.cards.get(t)).cloned();
        let rid = card.as_ref().and_then(|c| c.resource_id.clone()).unwrap_or_default();
        match a {
            Act::OpenTab => {
                if let Some(t) = target {
                    self.open_card(t, false);
                }
            }
            Act::MiniBrowser => self.events.push(DesktopEvent::MiniBrowser { id: rid }),
            Act::Details => self.events.push(DesktopEvent::Details { id: rid }),
            Act::UseInChat => self.events.push(DesktopEvent::UseInChat { id: rid }),
            Act::EditTitle => self.events.push(DesktopEvent::EditTitle { id: rid }),
            Act::Reprocess => self.events.push(DesktopEvent::Reprocess { id: rid }),
            Act::OpenContext => {
                if let Some(s) = card.and_then(|c| c.space_id) {
                    self.events.push(DesktopEvent::OpenContext { id: s });
                }
            }
            Act::AddToContext(space) => {
                let ok = self.store.as_ref().is_some_and(|s| s.add_resource_to_space(&space, &rid).is_ok());
                self.events.push(DesktopEvent::Toast(if ok { crate::i18n::tr("Añadido al contexto").into() } else { crate::i18n::tr("No se pudo añadir al contexto").into() }));
            }
            Act::CopyUrl => {
                if let Some(u) = card.and_then(|c| c.copy_url) {
                    ctx.copy_text(u);
                    self.events.push(DesktopEvent::Toast(crate::i18n::tr("¡URL copiada al portapapeles!").into()));
                }
            }
            Act::OpenSource => {
                if let Some(u) = card.and_then(|c| c.copy_url) {
                    self.events.push(DesktopEvent::OpenTab { url: u, active: true });
                }
            }
            Act::OpenInExplorer => match card.and_then(|c| c.path).filter(|p| p.is_file()) {
                Some(p) => {
                    let _ = std::process::Command::new("explorer.exe").arg(format!("/select,{}", p.display())).spawn();
                }
                None => self.events.push(DesktopEvent::Toast(crate::i18n::tr("Recurso no encontrado").into())),
            },
            Act::SetBackground => {
                if let Some(path) = card.and_then(|c| c.path) {
                    let palette = palette_of(&path);
                    if let Some(d) = self.desktop_mut() {
                        d.background_image = Some(DesktopBackground::Image { resource_id: rid.clone(), color_palette: palette, extra: Default::default() });
                    }
                    self.touch();
                    self.events.push(DesktopEvent::Wallpaper(Some(path)));
                }
            }
            Act::Remove => {
                if let Some(t) = target {
                    // Sobre una tarjeta de la selección: se quita toda la selección.
                    let ids: Vec<String> = if self.selected.contains(t) { self.selected.iter().cloned().collect() } else { vec![t.to_owned()] };
                    let n = self.remove_items(&ids);
                    if n > 1 {
                        self.events.push(DesktopEvent::Toast(removed_text(n)));
                    }
                }
            }
            Act::RemoveBackground => {
                self.dialog = Some(Confirm::new(crate::i18n::tr("Quitar fondo"), &["No se puede deshacer."], "Quitar", Act::RemoveBackground));
            }
            Act::ResetDesktop => {
                self.dialog = Some(Confirm::new(crate::i18n::tr("Restablecer escritorio"), &["No se puede deshacer.", "Your resources won't be deleted."], "Restablecer", Act::ResetDesktop));
            }
        }
    }

    fn confirmed(&mut self, a: Act) {
        match a {
            Act::RemoveBackground => {
                if let Some(d) = self.desktop_mut() {
                    d.background_image = None;
                }
                self.touch();
                self.events.push(DesktopEvent::Wallpaper(None));
                self.events.push(DesktopEvent::Toast("Background reset successfully!".into()));
            }
            Act::ResetDesktop => {
                // Las tarjetas se pueden recuperar con Ctrl+Z (el fondo no: el diálogo ya avisa).
                let ids: Vec<String> = self.items().iter().map(|i| i.id.clone()).collect();
                self.remove_items(&ids);
                if let Some(d) = self.desktop_mut() {
                    d.background_image = None;
                }
                self.cards.clear();
                self.touch();
                self.events.push(DesktopEvent::Wallpaper(None));
                self.events.push(DesktopEvent::Toast("Desktop reset successfully!".into()));
            }
            _ => {}
        }
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        self.flush();
    }
}

fn removed_text(n: usize) -> String {
    if n == 1 {
        crate::i18n::tr("1 tarjeta quitada del escritorio (Ctrl+Z para deshacer)").to_owned()
    } else {
        format!("{n} {}", crate::i18n::tr("tarjetas quitadas del escritorio (Ctrl+Z para deshacer)"))
    }
}

/// Lee el JSON de escritorios y pestañas, y guarda una copia de lo último que se leyó bien (`.json.bak`, una por arranque).
/// Si existe pero no se puede leer (otro proceso lo tiene un instante, o está cortado), se reintenta; si sigue fallando, se
/// aparta (`horizon-idb.json.roto-<ms>`) y se sigue con esa copia: así el siguiente guardado nunca pisa con un estado
/// vacío el único ejemplar de los escritorios del usuario.
pub fn load_or_set_aside(path: &Path) -> SavedState {
    let bak = path.with_extension("json.bak");
    for attempt in 0..3 {
        if !path.is_file() {
            break;
        }
        match surf_store::load_desktops(path) {
            Ok(s) => {
                let tmp = path.with_extension("json.bak.tmp");
                if std::fs::copy(path, &tmp).is_ok() {
                    let _ = std::fs::rename(&tmp, &bak);
                }
                return s;
            }
            Err(_) if attempt < 2 => std::thread::sleep(Duration::from_millis(60)),
            Err(_) => {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let _ = std::fs::copy(path, path.with_file_name(format!("{name}.roto-{}", model::now_ms())));
            }
        }
    }
    if bak.is_file() { surf_store::load_desktops(&bak).unwrap_or_default() } else { SavedState::default() }
}

/// Celdas de una imagen nueva según su proporción (3 de ancho; 2-6 de alto).
fn image_span(bytes: &[u8]) -> (i32, i32) {
    let Ok(img) = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map(|r| r.into_dimensions()) else { return (3, 3) };
    match img {
        Ok((w, h)) if w > 0 => {
            let width_px = 170.0;
            let h_px = width_px * h as f32 / w as f32;
            (3, (((h_px + 10.0) / 60.0).round() as i32).clamp(2, 6))
        }
        _ => (3, 3),
    }
}

/// Paleta de 5 colores de una imagen (`colorPalette` de `background_image`), como la guarda Surf.
fn palette_of(path: &Path) -> Option<Vec<[u8; 3]>> {
    let img = crate::wallpaper::open_srgb(&std::fs::read(path).ok()?)?;
    Some(crate::palette::of_background(&img.to_rgba8())).filter(|p| !p.is_empty())
}

/// Deja `src` como fondo de la aplicación (`<perfil>/wallpaper.<ext>`, la extensión según el contenido) o lo quita.
/// El fondo anterior no se borra: queda como `wallpaper.prev.<ext>`. Devuelve la ruta nueva.
pub fn apply_wallpaper(profile: &Path, src: Option<&Path>) -> Option<PathBuf> {
    let olds: Vec<PathBuf> = ["jpg", "png", "webp"].iter().map(|e| profile.join(format!("wallpaper.{e}"))).filter(|p| p.is_file()).collect();
    let new = match src {
        Some(s) => {
            let bytes = std::fs::read(s).ok()?;
            let ext = match image::guess_format(&bytes).ok()? {
                image::ImageFormat::Png => "png",
                image::ImageFormat::WebP => "webp",
                _ => "jpg",
            };
            let dst = profile.join(format!("wallpaper.{ext}"));
            let tmp = profile.join(format!("wallpaper.{ext}.tmp"));
            std::fs::write(&tmp, &bytes).ok()?;
            Some((tmp, dst))
        }
        None => None,
    };
    for o in &olds {
        let ext = o.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
        let _ = std::fs::rename(o, profile.join(format!("wallpaper.prev.{ext}")));
    }
    let (tmp, dst) = new?;
    std::fs::rename(&tmp, &dst).ok()?;
    Some(dst)
}

/// `.empty-state`: velo `rgba(255,255,255,.15)` de radio 24 y, abajo a la izquierda (relleno 4rem), el título
/// (1.875em, peso 500), dos párrafos (1.2em, peso 500, interlineado 1.5, al 85 %) y la flecha hacia la barra lateral.
fn paint_empty_state(p: &egui::Painter, area: Rect, look: Look) {
    p.rect_filled(area, 24.0, if look.dark { Color32::from_black_alpha(38) } else { Color32::from_white_alpha(38) });
    let c = look.contrast;
    let max_w = 37.0 * 7.6;
    let x = area.left() + 56.0;
    let mut y = area.bottom() - 56.0;
    // Flecha (`order: 45`, girada 180°): curva hacia arriba a la izquierda, al 40 %.
    let arrow_h = 141.0;
    let ay = y - arrow_h;
    let s = 1.165;
    let tr = |px: f32, py: f32| pos2(x + max_w - ((px + 70.0) * s + 14.6) + 14.0, ay + arrow_h - py * s + 14.0);
    let curve = egui::epaint::CubicBezierShape::from_points_stroke(
        [tr(176.8, 18.2), tr(101.3, 22.4), tr(43.9, 63.6), tr(28.8, 105.2)],
        false,
        Color32::TRANSPARENT,
        egui::Stroke::new(4.0, c.gamma_multiply(0.4)),
    );
    p.add(curve);
    p.line_segment([tr(28.9, 105.1), tr(28.9, 82.8)], egui::Stroke::new(4.0, c.gamma_multiply(0.4)));
    p.line_segment([tr(28.6, 104.9), tr(47.6, 94.1)], egui::Stroke::new(4.0, c.gamma_multiply(0.4)));
    y = ay;
    let para = |p: &egui::Painter, text: &str| p.layout(text.to_owned(), theme::ui(16.8, 500), c.gamma_multiply(0.85), max_w);
    let p2 = para(p, crate::i18n::tr("Coloca imágenes y GIF y ponlos como tema desde el menú contextual."));
    y -= p2.size().y;
    p.galley(pos2(x, y), p2, c);
    let p1 = para(p, crate::i18n::tr("Arrastra y suelta aquí pestañas, contextos y otros elementos de Mis cosas y de casi cualquier sitio."));
    y -= p1.size().y + 10.5;
    p.galley(pos2(x, y), p1, c);
    let h = p.layout(crate::i18n::tr("Tu escritorio está vacío").to_owned(), theme::ui(26.25, 500), c, max_w);
    y -= h.size().y + 13.1;
    p.galley(pos2(x, y), h, c);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("surf-desk-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let it = |id: &str, x: i64| format!(r#"{{"visible":false,"x":{x},"y":2,"width":3,"height":3,"z":1,"id":"{id}","type":"resource","resourceId":"r-{id}"}}"#);
        let json = format!(
            r#"{{"desktop":[{{"id":"$$default","items":[{},{},{}]}},{{"id":"otro","items":[{}]}}],"tabs":[{{"id":"t1","type":"page","currentLocation":"https://example.com/"}}]}}"#,
            it("a", 1),
            it("b", 5),
            it("c", 9),
            it("z", 1)
        );
        std::fs::write(json_path(&dir), json).unwrap();
        dir
    }

    fn ids(dir: &Path, scope: &str) -> Vec<(String, i64)> {
        let s = surf_store::load_desktops(&json_path(dir)).unwrap();
        s.desktop(scope).map(|d| d.items.iter().map(|i| (i.id.clone(), i.x)).collect()).unwrap_or_default()
    }

    #[test]
    fn removing_a_group_is_saved_and_can_be_undone() {
        let dir = profile("undo");
        let mut d = Desktop::new(&dir);
        assert_eq!(d.remove_items(&["a".into(), "b".into(), "no-existe".into()]), 2);
        d.flush();
        assert_eq!(ids(&dir, "$$default"), vec![("c".into(), 9)]);
        // Lo demás del fichero no se toca.
        assert_eq!(ids(&dir, "otro"), vec![("z".into(), 1)]);
        assert!(std::fs::read_to_string(json_path(&dir)).unwrap().contains("https://example.com/"));
        assert!(d.undo_remove());
        assert!(!d.undo_remove(), "solo se deshace una vez");
        d.flush();
        let mut back = ids(&dir, "$$default");
        back.sort();
        assert_eq!(back, vec![("a".into(), 1), ("b".into(), 5), ("c".into(), 9)]);
        drop(d);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unreadable_desktops_file_is_set_aside_not_overwritten() {
        let dir = profile("roto");
        std::fs::write(json_path(&dir), "{esto no es json").unwrap();
        let st = load_or_set_aside(&json_path(&dir));
        assert!(st.desktops.is_empty());
        let aside: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("horizon-idb.json.roto-")).collect();
        assert_eq!(aside.len(), 1);
        assert_eq!(std::fs::read_to_string(aside[0].path()).unwrap(), "{esto no es json");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

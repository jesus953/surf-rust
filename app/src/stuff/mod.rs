//! «Mis cosas» (spec 07, Ctrl+O): el cajón con todo lo guardado (Library, Contexts, Notes, History y cada
//! contexto), su búsqueda, filtros, orden, selección, detalles, menús y arrastre; y el acto de guardar (pestañas,
//! archivos, imágenes, texto pegado) con sus avisos y el estado del botón de guardar de cada pestaña.
//!
//! - `data`: lectura y escritura sobre `surf_store` (sin interfaz, con pruebas).
//! - `cleanup`: «Limpieza automática de nombres de archivo» con `surf-ai` (en un hilo).
//! - `card`: tarjetas de recurso a la escala de Mis cosas (mampostería).
//! - `backdrop`: la página (foto) y el cristal detrás del cajón.
//! - `ui`: el cajón (`impl App`). `save`: guardar desde pestañas y API para otras piezas. `stack`: pila del pie de la
//!   barra lateral. `test`: órdenes `{"stuff":[…]}` del control de pruebas.
pub mod backdrop;
pub mod card;
pub mod cleanup;
pub mod data;
pub mod save;
pub mod stack;
pub mod test;
pub mod ui;

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Instant;

use surf_store::{builtin, Entry, KindFilter, ListOptions, Order, SearchOptions, SortBy, Store};

use crate::desktop::media::Media;
use crate::desktop::source::{self, CardData, CardKind};
use crate::web::TabId;

/// Vista de la zona principal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum View {
    Library,
    Contexts,
    Notes,
    History,
    Space(String),
}

impl View {
    pub fn space_id(&self) -> Option<&str> {
        match self {
            View::Space(id) => Some(id),
            _ => None,
        }
    }
}

/// Cómo se colocan las tarjetas («Tipo de vista»).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Masonry,
    Grid,
}

/// Un elemento de la zona principal.
#[derive(Clone, Debug)]
pub enum Item {
    Resource { id: String, card: CardData, created: String, updated: String },
    Space { id: String, card: CardData },
    History {
        id: String,
        url: String,
        title: String,
        /// Fecha de la visita (la vista de tarjetas de 21g no la enseña; el orden ya viene del almacén).
        #[allow(dead_code)]
        when: String,
    },
}

impl Item {
    pub fn id(&self) -> &str {
        match self {
            Item::Resource { id, .. } | Item::Space { id, .. } | Item::History { id, .. } => id,
        }
    }
    pub fn card(&self) -> Option<&CardData> {
        match self {
            Item::Resource { card, .. } | Item::Space { card, .. } => Some(card),
            Item::History { .. } => None,
        }
    }
}

/// Estado del botón de guardar de una pestaña (`bookmarkingState` de Surf; vuelve a nada 1,5 s después).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveState {
    InProgress,
    Success,
    Error,
}

/// Contexto de la columna izquierda.
#[derive(Clone, Debug)]
pub struct Ctx {
    pub id: String,
    pub name: String,
    pub emoji: String,
    pub pinned: bool,
    pub hue: f32,
}

/// Edición en línea (título de un recurso, nombre de un contexto o búsqueda).
#[derive(Clone, Debug)]
pub struct Edit {
    pub target: EditTarget,
    pub text: String,
    pub focus: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditTarget {
    Resource(String),
    Context(String),
}

/// Arrastre de tarjetas desde Mis cosas (a un contexto de la columna, al escritorio o a la barra de pestañas).
#[derive(Clone, Debug)]
pub struct Drag {
    pub ids: Vec<String>,
    pub start: egui::Pos2,
    pub pos: egui::Pos2,
    pub active: bool,
}

/// Lo que pide confirmación (diálogo de Surf).
#[derive(Clone, Debug)]
pub enum Confirm {
    DeleteResources(Vec<String>),
    DeleteContext(String),
    /// Botón de guardar de una pestaña ya guardada: «Borrar de Mis cosas».
    UnsaveTab(TabId, String),
}

pub struct Stuff {
    pub open: bool,
    pub opened_at: Option<Instant>,
    pub closing: Option<Instant>,
    profile: PathBuf,
    store: Option<Store>,
    store_tried: bool,
    pub view: View,
    pub query: String,
    pub search_open: bool,
    pub search_focus: bool,
    pub filter: Option<KindFilter>,
    pub sort: Option<SortBy>,
    pub order: Option<Order>,
    pub layout_override: HashMap<String, Layout>,
    pub items: Vec<Item>,
    pub total: usize,
    pub dirty: bool,
    pub ctxs: Vec<Ctx>,
    pub selected: BTreeSet<String>,
    pub select_mode: bool,
    pub edit: Option<Edit>,
    pub details: Option<String>,
    pub confirm: Option<crate::desktop::dialog::Confirm<Confirm>>,
    pub scroll: f32,
    pub media: Option<Media>,
    /// Fondo de la cabecera de las vistas integradas (`vendorBackgroundLight/Dark`): (oscuro, textura).
    pub vendor: Option<(bool, egui::TextureHandle)>,
    /// Degradado de la carpeta de la vista «Contexts» (textura de 2×2 que el muestreo lineal interpola).
    pub folder_tex: Option<egui::TextureHandle>,
    pub aspect: HashMap<String, Option<f32>>,
    pub drag: Option<Drag>,
    /// «Archivo → Importar archivos»: lo que se elija en el cuadro de Windows (abierto en otro hilo).
    pub import_rx: Option<Receiver<Vec<PathBuf>>>,
    /// Arrastre de una tarjeta de la pila del pie de la barra lateral (se suelta en el escritorio).
    pub stack_drag: Option<Drag>,
    /// Caja de la barra lateral si la pila se ha pintado en este fotograma (la barra asomada se esconde al sacar la
    /// tarjeta: el arrastre sigue en `stuff_stack_drag_update`).
    pub stack_side: Option<egui::Rect>,
    /// Tarjeta arrastrada desde la pila y dónde se cogió dentro de ella (para pintarla bajo el ratón).
    pub stack_drag_card: Option<(CardData, egui::Vec2)>,
    /// Tamaño elegido con los tiradores (si no, el de Surf: 90 % del alto, ancho hasta 2000).
    pub size: Option<egui::Vec2>,
    pub resizing: Option<(u8, egui::Pos2, egui::Vec2)>,
    /// Foto de la página de detrás del cajón (y su copia de cristal), ver `backdrop`.
    pub shot: backdrop::PageShot,
    // Guardar.
    pub tab_state: HashMap<TabId, (SaveState, Instant)>,
    pub saved_cache: HashMap<String, bool>,
    pub pending: Vec<save::Pending>,
    pub cleanup_tx: Sender<cleanup::Cleaned>,
    pub cleanup_rx: Receiver<cleanup::Cleaned>,
    pub cleanup_wait: Vec<(Instant, cleanup::Cleaned, String)>,
    // Pila de la barra lateral.
    pub stack: Vec<CardData>,
    pub stack_dirty: bool,
    pub stack_media: Option<Media>,
    /// Abanico de la pila al pasar el ratón (`stack::Fan`).
    pub fan: stack::Fan,
    /// Para despertar la interfaz desde los hilos (extracción, limpieza de nombres).
    pub repaint: Option<egui::Context>,
    /// Elementos a los que se refiere el menú o desplegable abierto (las acciones del kit solo llevan un número).
    pub menu_ids: Vec<String>,
    /// Contextos del submenú «Añadir al contexto» del menú abierto (índice = `arg`).
    pub menu_ctxs: Vec<String>,
    /// Sube con cada `changed()`: `contexts/` recarga su lista de contextos al verlo cambiar.
    pub gen: u64,
}

impl Stuff {
    pub fn new(profile: &Path) -> Self {
        let (cleanup_tx, cleanup_rx) = channel();
        Self {
            open: false,
            opened_at: None,
            closing: None,
            profile: profile.to_path_buf(),
            store: None,
            store_tried: false,
            view: View::Library,
            query: String::new(),
            search_open: false,
            search_focus: false,
            filter: None,
            sort: None,
            order: None,
            layout_override: HashMap::new(),
            items: Vec::new(),
            total: 0,
            dirty: true,
            ctxs: Vec::new(),
            selected: BTreeSet::new(),
            select_mode: false,
            edit: None,
            details: None,
            confirm: None,
            scroll: 0.0,
            media: None,
            vendor: None,
            folder_tex: None,
            aspect: HashMap::new(),
            drag: None,
            import_rx: None,
            stack_drag: None,
            stack_side: None,
            stack_drag_card: None,
            size: None,
            resizing: None,
            shot: backdrop::PageShot::default(),
            tab_state: HashMap::new(),
            saved_cache: HashMap::new(),
            pending: Vec::new(),
            cleanup_tx,
            cleanup_rx,
            cleanup_wait: Vec::new(),
            stack: Vec::new(),
            stack_dirty: true,
            stack_media: None,
            fan: stack::Fan::default(),
            repaint: None,
            menu_ids: Vec::new(),
            menu_ctxs: Vec::new(),
            gen: 0,
        }
    }

    /// El almacén (`<perfil>/sffs_backend`), abierto la primera vez que hace falta. Si no hay perfil, se crea vacío.
    pub fn store(&mut self) -> Option<&Store> {
        if !self.store_tried {
            self.store_tried = true;
            self.store = Store::open(&self.profile).or_else(|_| Store::open_or_create(&self.profile)).ok();
        }
        self.store.as_ref()
    }

    /// Algo cambió en los datos: recargar la vista, la pila y el estado de los botones de guardar.
    pub fn changed(&mut self) {
        self.gen += 1;
        self.dirty = true;
        self.stack_dirty = true;
        self.saved_cache.clear();
    }

    pub fn layout(&self) -> Layout {
        let key = self.view_key();
        if let Some(l) = self.layout_override.get(&key) {
            return *l;
        }
        match &self.view {
            View::Notes | View::Contexts => Layout::Grid,
            _ => Layout::Masonry,
        }
    }

    fn view_key(&self) -> String {
        match &self.view {
            View::Library => builtin::EVERYTHING.into(),
            View::Contexts => builtin::ALL_SPACES.into(),
            View::Notes => builtin::NOTES.into(),
            View::History => builtin::BROWSING_HISTORY.into(),
            View::Space(id) => id.clone(),
        }
    }

    /// Cambia de vista (columna izquierda): limpia búsqueda, selección y desplazamiento.
    pub fn set_view(&mut self, v: View) {
        if self.view != v {
            self.view = v;
            self.selected.clear();
            self.select_mode = false;
            self.scroll = 0.0;
            self.sort = None;
            self.order = None;
            self.filter = None;
        }
        self.dirty = true;
    }

    /// Recarga contextos y elementos si hace falta.
    pub fn reload(&mut self) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        let view = self.view.clone();
        let (query, filter, sort, order) = (self.query.trim().to_owned(), self.filter, self.sort, self.order);
        let Some(store) = self.store() else {
            self.items.clear();
            return;
        };
        let ctxs = load_ctxs(store);
        let items = load_items(store, &view, &query, filter, sort, order);
        self.ctxs = ctxs;
        self.total = items.len();
        self.items = items;
        // La vista de un contexto que ya no existe vuelve a Library.
        if let View::Space(id) = &self.view {
            if !self.ctxs.iter().any(|c| &c.id == id) {
                self.view = View::Library;
                self.dirty = true;
            }
        }
        let ids: BTreeSet<String> = self.items.iter().map(|i| i.id().to_owned()).collect();
        self.selected.retain(|s| ids.contains(s));
        if self.details.as_ref().is_some_and(|d| self.store.as_ref().and_then(|s| s.get_resource(d).ok().flatten()).is_none()) {
            self.details = None;
        }
    }

    /// Proporción (alto/ancho) de la imagen de una tarjeta, leyendo solo la cabecera del fichero.
    pub fn aspect_of(&mut self, d: &CardData) -> Option<f32> {
        let key = d.resource_id.clone()?;
        if let Some(a) = self.aspect.get(&key) {
            return *a;
        }
        let a = match (d.kind, &d.path) {
            (CardKind::Image, Some(p)) => image::ImageReader::open(p).ok().and_then(|r| r.with_guessed_format().ok()).and_then(|r| r.into_dimensions().ok()).map(|(w, h)| h as f32 / w.max(1) as f32),
            _ => None,
        };
        self.aspect.insert(key, a);
        a
    }

    pub fn ctx_name(&self, id: &str) -> Option<&str> {
        self.ctxs.iter().find(|c| c.id == id).map(|c| c.name.as_str())
    }
}

fn load_ctxs(store: &Store) -> Vec<Ctx> {
    let Ok(s) = store.sorted_spaces() else { return Vec::new() };
    s.pinned
        .iter()
        .chain(s.unpinned.iter())
        .filter(|sp| !sp.is_temp() && !sp.name().is_empty())
        .map(|sp| Ctx { id: sp.id.clone(), name: sp.name().to_owned(), emoji: sp.data.emoji().unwrap_or_default().to_owned(), pinned: sp.data.pinned(), hue: source::hue_of(&sp.id) })
        .collect()
}

fn resource_item(store: &Store, r: &surf_store::ResourceItem) -> Item {
    let mut card = source::resource_card(Some(store), &r.id);
    if card.kind == CardKind::Note && card.title.is_empty() {
        card.title = String::new();
    }
    if card.kind == CardKind::Note {
        card.source_text = time_label(&r.updated_at);
    }
    Item::Resource { id: r.id.clone(), card, created: r.created_at.clone(), updated: r.updated_at.clone() }
}

fn space_item(store: &Store, id: &str) -> Item {
    Item::Space { id: id.to_owned(), card: source::space_card(Some(store), id) }
}

/// Elementos de una vista, con búsqueda, filtro por tipo y orden.
pub fn load_items(store: &Store, view: &View, query: &str, filter: Option<KindFilter>, sort: Option<SortBy>, order: Option<Order>) -> Vec<Item> {
    if *view == View::History {
        let q = query.to_lowercase();
        return store
            .history_view(500)
            .unwrap_or_default()
            .into_iter()
            .filter(|e| e.is_navigation())
            .filter(|e| q.is_empty() || e.url.as_deref().unwrap_or("").to_lowercase().contains(&q) || e.title.as_deref().unwrap_or("").to_lowercase().contains(&q))
            .map(|e| Item::History { id: e.id.clone(), url: e.url.clone().unwrap_or_default(), title: e.title.clone().unwrap_or_default(), when: e.created_at.clone() })
            .collect();
    }
    if *view == View::Contexts {
        let q = query.to_lowercase();
        return load_ctxs(store).into_iter().filter(|c| q.is_empty() || c.name.to_lowercase().contains(&q)).map(|c| space_item(store, &c.id)).collect();
    }
    let space = view.space_id().map(str::to_owned);
    let mut out: Vec<Item> = Vec::new();
    if !query.is_empty() {
        let opts = SearchOptions { space_id: space.clone(), kind: if *view == View::Notes { Some(KindFilter::Notes) } else { filter }, short_fallback: true, ..Default::default() };
        if let Ok(res) = store.search(query, &opts) {
            if filter.is_none() || filter == Some(KindFilter::Contexts) {
                for s in &res.spaces {
                    if !s.is_temp() {
                        out.push(space_item(store, &s.id));
                    }
                }
            }
            if filter != Some(KindFilter::Contexts) {
                for h in &res.resources {
                    out.push(resource_item(store, &h.resource));
                }
            }
        }
        return out;
    }
    let mut opts = match view {
        View::Library => ListOptions::everything(),
        View::Notes => ListOptions::notes(),
        View::Space(id) => ListOptions::space(id),
        View::Contexts | View::History => unreachable!(),
    };
    if let Some(f) = filter {
        opts = opts.kind(f);
    }
    if space.is_some() {
        opts.sort_by = sort;
        opts.order = order;
    }
    if let Ok(page) = store.list(&opts) {
        for e in &page.items {
            match e {
                Entry::Resource(r) => out.push(resource_item(store, r)),
                Entry::Space(s) if !s.is_temp() && !s.name().is_empty() => out.push(space_item(store, &s.id)),
                Entry::Space(_) => {}
            }
        }
    }
    // Vistas integradas: orden elegido en «Cambiar cómo se muestran» (por defecto, el de Surf para cada vista).
    if space.is_none() && (sort.is_some() || order.is_some()) {
        let by_updated = matches!(sort, Some(SortBy::Updated));
        let asc = matches!(order, Some(Order::Asc));
        out.sort_by(|a, b| {
            let k = |i: &Item| match i {
                Item::Resource { created, updated, .. } => if by_updated { updated.clone() } else { created.clone() },
                _ => String::new(),
            };
            let o = k(b).cmp(&k(a));
            if asc { o.reverse() } else { o }
        });
    }
    out
}

/// Fecha corta para el pie de las notas («Hoy», «Ayer», o día y mes).
pub fn time_label(stamp: &str) -> String {
    let Some(t) = surf_store::time::parse(stamp) else { return String::new() };
    let local = t.with_timezone(&surf_store::chrono::Local);
    let today = surf_store::chrono::Local::now().date_naive();
    let d = local.date_naive();
    if d == today {
        crate::i18n::tr("Hoy").to_owned()
    } else if today.pred_opt() == Some(d) {
        crate::i18n::tr("Ayer").to_owned()
    } else {
        local.format("%d/%m/%Y").to_string()
    }
}

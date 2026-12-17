//! Extensiones instaladas en Surf.
//!
//! Surf (electron-chrome-web-store) las guarda descomprimidas en `<perfil>/Extensions/<id>/<versión>_0/`, con la
//! `key` de la tienda en el manifiesto (así el id es el mismo al cargarlas sueltas). Una carpeta `<id>` vacía es una
//! extensión desinstalada. Surf no tiene «desactivada»: todo lo instalado se carga.
//! La aplicación las espera en `<perfil>/ext/<id>/` (el contenido de la carpeta de versión).
//!
//! Sus datos (`chrome.storage.local`) son una carpeta LevelDB por extensión en
//! `Partitions/horizon/Local Extension Settings/<id>`; se copian a la carpeta equivalente del perfil de WebView2
//! (`web/EBWebView/Default/Local Extension Settings/<id>`) solo si allí no hay nada todavía.
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::ledger::{self, Decision};
use super::{snapshot, Category, CategoryReport, Ctx, Status};

/// Un id de extensión de Chromium: 32 letras de la «a» a la «p».
fn is_extension_id(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| (b'a'..=b'p').contains(&b))
}

/// «25.5.1_0» → [25, 5, 1, 0] para ordenar versiones.
fn version_key(dir_name: &str) -> Vec<u64> {
    dir_name.split(['.', '_']).map(|p| p.parse().unwrap_or(0)).collect()
}

pub struct Found {
    pub id: String,
    /// Carpeta de la versión más reciente (la que tiene `manifest.json`).
    pub dir: PathBuf,
    pub version: String,
}

/// Extensiones instaladas en un perfil de Surf.
pub fn installed(src: &Path) -> Vec<Found> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(src.join("Extensions")) else { return out };
    for e in rd.flatten() {
        let id = e.file_name().to_string_lossy().into_owned();
        if !is_extension_id(&id) || !e.path().is_dir() {
            continue;
        }
        let mut versions: Vec<(Vec<u64>, PathBuf)> = std::fs::read_dir(e.path())
            .map(|rd| rd.flatten().filter(|v| v.path().join("manifest.json").is_file()).map(|v| (version_key(&v.file_name().to_string_lossy()), v.path())).collect())
            .unwrap_or_default();
        versions.sort();
        let Some((_, dir)) = versions.pop() else { continue };
        let manifest: Option<Value> = std::fs::read(dir.join("manifest.json")).ok().and_then(|b| serde_json::from_str(String::from_utf8_lossy(&b).trim_start_matches('\u{feff}')).ok());
        let Some(manifest) = manifest else { continue };
        let version = manifest.get("version").and_then(Value::as_str).unwrap_or_default().to_owned();
        out.push(Found { id, dir, version });
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// Huella de una carpeta de extensión: versión + lista de archivos con su tamaño.
fn tree_hash(dir: &Path, version: &str) -> Option<String> {
    let files = snapshot::walk(dir).ok()?;
    let mut text = format!("v={version}\n");
    for (rel, len) in files {
        text.push_str(&format!("{rel}\t{len}\n"));
    }
    Some(ledger::sha_hex(text.as_bytes()))
}

fn copy_tree(src: &Path, dst: &Path) -> std::io::Result<u64> {
    let mut bytes = 0;
    std::fs::create_dir_all(dst)?;
    for (rel, _) in snapshot::walk(src)? {
        bytes += snapshot::copy_file(&src.join(&rel), &dst.join(&rel), |_| {})?;
    }
    Ok(bytes)
}

pub(crate) fn import(ctx: &mut Ctx) -> Vec<CategoryReport> {
    ctx.stage(Category::Extensions, "Importando las extensiones…");
    let found = installed(ctx.src());
    let mut out = Vec::new();
    let empty_dirs = std::fs::read_dir(ctx.src().join("Extensions")).map(|rd| rd.flatten().filter(|e| is_extension_id(&e.file_name().to_string_lossy())).count()).unwrap_or(0).saturating_sub(found.len());
    if ctx.wants(Category::Extensions) {
        let mut r = CategoryReport::new(Category::Extensions, Status::Skipped).count("instaladas_en_surf", found.len()).count("desinstaladas_omitidas", empty_dirs);
        let (mut created, mut updated, mut unchanged, mut kept, mut failed) = (0, 0, 0, 0, 0);
        for (i, ext) in found.iter().enumerate() {
            ctx.progress(Category::Extensions, i as u64, found.len() as u64);
            match import_one(ctx, ext) {
                Ok(super::Put::Created) => created += 1,
                Ok(super::Put::Updated) => updated += 1,
                Ok(super::Put::Unchanged) => unchanged += 1,
                Ok(super::Put::Kept) => kept += 1,
                Err(e) => {
                    failed += 1;
                    r.notes.push(format!("{}: {e}", ext.id));
                }
            }
        }
        ctx.progress(Category::Extensions, found.len() as u64, found.len() as u64);
        r = r.count("nuevas", created).count("actualizadas", updated).count("sin_cambios", unchanged).count("conservadas_de_la_copia", kept).count("fallidas", failed);
        r.status = if found.is_empty() {
            Status::Skipped
        } else if failed > 0 {
            if failed == found.len() { Status::Failed } else { Status::Partial }
        } else if created > 0 {
            Status::Imported
        } else if updated > 0 {
            Status::Updated
        } else if unchanged > 0 {
            Status::Unchanged
        } else {
            Status::Kept
        };
        if kept > 0 {
            r.notes.push(format!("{kept} extensiones ya estaban en la copia con otro contenido y se conservan"));
        }
        r.notes.push("Surf no guarda «activada/desactivada» por extensión: se traen todas las instaladas".into());
        out.push(r);
    }
    if ctx.wants(Category::ExtensionStorage) {
        out.push(import_storage(ctx, &found));
    }
    out
}

fn import_one(ctx: &mut Ctx, ext: &Found) -> Result<super::Put, String> {
    let name = format!("ext/{}", ext.id);
    let dst = ctx.dest().join("ext").join(&ext.id);
    let source = tree_hash(&ext.dir, &ext.version).ok_or("no se pudo leer la carpeta de la extensión")?;
    let current = if dst.is_dir() {
        let v = std::fs::read(dst.join("manifest.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).and_then(|m| m.get("version").and_then(Value::as_str).map(str::to_owned)).unwrap_or_default();
        tree_hash(&dst, &v)
    } else {
        None
    };
    // Lo que se escribe es una copia exacta: su huella es la del origen.
    match ledger::decide(ctx.ledger.artifacts.get(&name), current.as_deref(), &source, Some(&source), ctx.opts.existing) {
        Decision::Unchanged => {
            ctx.ledger.record(&name, &source, &source);
            Ok(super::Put::Unchanged)
        }
        Decision::Keep => Ok(super::Put::Kept),
        Decision::Write { backup, existed } => {
            if !ctx.dry() {
                // Se copia a una carpeta provisional y se cambia de golpe: nunca queda una extensión a medias.
                let staging = ctx.tmp.path().join("ext").join(&ext.id);
                let _ = std::fs::remove_dir_all(&staging);
                copy_tree(&ext.dir, &staging).map_err(|e| format!("no se pudo copiar: {e}"))?;
                if dst.exists() {
                    if backup {
                        ctx.backup.stash(&dst, &format!("ext/{}", ext.id)).map_err(|e| format!("no se pudo apartar la versión anterior: {e}"))?;
                    } else {
                        std::fs::remove_dir_all(&dst).map_err(|e| format!("no se pudo quitar la versión anterior (¿la aplicación está abierta?): {e}"))?;
                    }
                }
                std::fs::create_dir_all(ctx.dest().join("ext")).map_err(|e| e.to_string())?;
                std::fs::rename(&staging, &dst).map_err(|e| format!("no se pudo colocar la extensión: {e}"))?;
                ctx.ledger.record(&name, &source, &source);
            }
            Ok(if existed { super::Put::Updated } else { super::Put::Created })
        }
    }
}

/// Carpeta del perfil de WebView2 donde Chromium guarda `chrome.storage.local` de cada extensión.
pub fn webview_extension_settings(dest: &Path) -> PathBuf {
    dest.join("web").join("EBWebView").join("Default").join("Local Extension Settings")
}

fn import_storage(ctx: &mut Ctx, found: &[Found]) -> CategoryReport {
    let src_root = ctx.src().join("Partitions").join("horizon").join("Local Extension Settings");
    let dst_root = webview_extension_settings(ctx.dest());
    let mut r = CategoryReport::new(Category::ExtensionStorage, Status::Skipped);
    let (mut copied, mut present, mut none, mut failed) = (0, 0, 0, 0);
    for ext in found {
        let (src, dst) = (src_root.join(&ext.id), dst_root.join(&ext.id));
        if !src.join("CURRENT").is_file() {
            none += 1;
            continue;
        }
        if dst.exists() {
            // Nunca se pisa lo que la extensión ya haya guardado en la copia.
            present += 1;
            continue;
        }
        if ctx.dry() {
            copied += 1;
            continue;
        }
        let staging = ctx.tmp.path().join("ext-storage").join(&ext.id);
        let ok = snapshot::snapshot_leveldb(&src, &staging).and_then(|()| {
            std::fs::create_dir_all(&dst_root)?;
            std::fs::rename(&staging, &dst)
        });
        match ok {
            Ok(()) => copied += 1,
            Err(e) => {
                failed += 1;
                r.notes.push(format!("{}: {e}", ext.id));
            }
        }
    }
    r = r.count("copiadas", copied).count("ya_tenían_datos_en_la_copia", present).count("sin_datos_en_surf", none).count("fallidas", failed);
    r.status = if failed > 0 {
        Status::Partial
    } else if copied > 0 {
        Status::Imported
    } else if present > 0 {
        Status::Unchanged
    } else {
        Status::Skipped
    };
    r.notes.push("solo `chrome.storage.local`; la IndexedDB de las extensiones (cachés de filtros, bóvedas) y `storage.session` no se copian: cada extensión los rehace, y las que tienen cuenta pedirán entrar otra vez".into());
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_newest_version_and_skips_uninstalled() {
        let t = snapshot::TempDir::new(&std::env::temp_dir(), "ext").unwrap();
        let root = t.path().join("Extensions");
        let id1 = "abcdefghijklmnopabcdefghijklmnop";
        let id2 = "ponmlkjihgfedcbaponmlkjihgfedcba";
        for (v, ver) in [("1.9.0_0", "1.9.0"), ("1.10.0_0", "1.10.0")] {
            std::fs::create_dir_all(root.join(id1).join(v)).unwrap();
            std::fs::write(root.join(id1).join(v).join("manifest.json"), format!(r#"{{"manifest_version":3,"version":"{ver}","key":"k"}}"#)).unwrap();
        }
        std::fs::create_dir_all(root.join(id2)).unwrap(); // desinstalada
        std::fs::create_dir_all(root.join("Temp")).unwrap(); // no es un id
        let found = installed(t.path());
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].id.as_str(), found[0].version.as_str()), (id1, "1.10.0"));
        assert!(found[0].dir.ends_with("1.10.0_0"));
        assert!(is_extension_id(id1) && !is_extension_id("Temp") && !is_extension_id("abcdefghijklmnopabcdefghijklmnoz"));
    }
}

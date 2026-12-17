//! Instalar y actualizar desde la Chrome Web Store, como hace Surf (electron-chrome-web-store): se descarga el CRX
//! del punto de actualización público de Google, se comprueba (CRX3 + firma + id), se descomprime con rutas
//! validadas en una carpeta de preparación y, solo cuando el usuario ha visto los permisos y acepta, pasa a
//! `<perfil>/ext/<id>`. El paquete es ajeno y no se ejecuta nada de él aquí.
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

use super::{crx, manifest::Manifest, registry, zip};

/// Paquete descargado, comprobado y descomprimido, pendiente de que el usuario acepte.
#[derive(Debug)]
pub struct Staged {
    pub id: String,
    pub dir: PathBuf,
    pub manifest: Manifest,
    pub warnings: Vec<String>,
    /// Versión instalada ahora (si es una actualización).
    pub installed_version: Option<String>,
}

/// URL del CRX de una extensión (la misma que usa Chrome para instalar desde la tienda).
pub fn crx_url(id: &str, prodversion: &str) -> String {
    format!("https://clients2.google.com/service/update2/crx?response=redirect&prodversion={prodversion}&acceptformat=crx3&x=id%3D{id}%26installsource%3Dondemand%26uc")
}

/// Descarga con límite de tamaño (URLMon sigue la redirección a googleusercontent).
pub fn download(url: &str, max: usize) -> Result<Vec<u8>, String> {
    use windows::core::HSTRING;
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, IStream, COINIT_MULTITHREADED};
    use windows::Win32::System::Com::Urlmon::URLOpenBlockingStreamW;
    unsafe {
        let co = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let res = (|| {
            let mut stream: Option<IStream> = None;
            URLOpenBlockingStreamW(None, &HSTRING::from(url), &mut stream, 0, None).map_err(|e| format!("descarga: {e}"))?;
            let stream = stream.ok_or("descarga vacía")?;
            let mut out = Vec::new();
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                let mut read = 0u32;
                let hr = stream.Read(buf.as_mut_ptr() as *mut _, buf.len() as u32, Some(&mut read));
                if hr.is_err() {
                    return Err(format!("descarga: {hr:?}"));
                }
                if read == 0 {
                    break;
                }
                out.extend_from_slice(&buf[..read as usize]);
                if out.len() > max {
                    return Err("el paquete supera el tamaño máximo".into());
                }
            }
            Ok(out)
        })();
        if co {
            CoUninitialize();
        }
        res
    }
}

/// Comprueba y descomprime un CRX ya descargado en `<perfil>/ext-staging/<id>-<n>`.
pub fn stage_bytes(profile: &Path, id: &str, bytes: &[u8]) -> Result<Staged, String> {
    if !crx::valid_id(id) {
        return Err("id de extensión no válido".into());
    }
    let v = crx::verify(bytes, id)?;
    debug_assert_eq!(v.id, id);
    let list = zip::entries(v.archive).map_err(|e| e.to_string())?;
    let mbytes = zip::read_named(v.archive, &list, "manifest.json").map_err(|e| e.to_string())?.ok_or("el paquete no tiene manifest.json")?;
    // Primera lectura sin traducir (todavía no hay carpeta): solo para rechazar pronto lo que no sirve.
    Manifest::parse(&mbytes, |_, _| None).ok_or("manifest.json no válido")?;
    let root = profile.join("ext-staging");
    std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let mut dir = root.join(id);
    let mut n = 1;
    while dir.exists() {
        dir = root.join(format!("{id}-{n}"));
        n += 1;
    }
    if let Err(e) = zip::extract(v.archive, &dir) {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(e.to_string());
    }
    // Clave del CRX en el manifiesto: así el id en WebView2 (que carga la carpeta descomprimida) es el de la tienda.
    let done = (|| -> Result<Manifest, String> {
        let mp = dir.join("manifest.json");
        let mut val: serde_json::Value = serde_json::from_slice(super::manifest::strip_bom(&std::fs::read(&mp).map_err(|e| e.to_string())?)).map_err(|e| e.to_string())?;
        let obj = val.as_object_mut().ok_or("manifest.json no válido")?;
        obj.insert("key".into(), serde_json::Value::String(crx::base64(v.public_key)));
        std::fs::write(&mp, serde_json::to_vec_pretty(&val).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        Manifest::load(&dir).ok_or_else(|| "manifest.json no válido".to_owned())
    })();
    let manifest = match done {
        Ok(m) => m,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(e);
        }
    };
    let warnings = super::manifest::warnings(&manifest);
    let installed_version = Manifest::load(&profile.join("ext").join(id)).map(|m| m.version);
    Ok(Staged { id: id.to_owned(), dir, manifest, warnings, installed_version })
}

/// Descarga y prepara en un hilo aparte. El resultado llega por el canal.
pub fn start(profile: PathBuf, id: String, prodversion: String, repaint: egui::Context) -> Receiver<(String, Result<Staged, String>)> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let res = download(&crx_url(&id, &prodversion), crx::MAX_CRX).and_then(|b| stage_bytes(&profile, &id, &b));
        let _ = tx.send((id, res));
        repaint.request_repaint();
    });
    rx
}

/// El usuario acepta: la carpeta preparada pasa a `ext/<id>` (la anterior, si la hay, a `ext-removed/`).
pub fn commit(profile: &Path, s: &Staged) -> Result<PathBuf, String> {
    let ext = profile.join("ext");
    std::fs::create_dir_all(&ext).map_err(|e| e.to_string())?;
    let dst = ext.join(&s.id);
    if dst.exists() {
        registry::move_to_removed(profile, &dst, &format!("{}-v{}", s.id, s.installed_version.as_deref().unwrap_or("old"))).map_err(|e| e.to_string())?;
    }
    std::fs::rename(&s.dir, &dst).map_err(|e| e.to_string())?;
    registry::bump();
    Ok(dst)
}

pub fn discard(s: &Staged) {
    let _ = std::fs::remove_dir_all(&s.dir);
}

/// ¿`a` es más nueva que `b`? (versiones de Chrome: hasta 4 números separados por puntos).
pub fn newer(a: &str, b: &str) -> bool {
    let p = |s: &str| s.split('.').map(|x| x.trim().parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    let (mut x, mut y) = (p(a), p(b));
    let n = x.len().max(y.len());
    x.resize(n, 0);
    y.resize(n, 0);
    x > y
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ext::crx::tests::{make_crx, TestKey};
    use crate::ext::zip::tests::{make_zip, tmp};

    #[test]
    fn stage_and_commit_synthetic_crx() {
        let p = tmp("install");
        std::fs::create_dir_all(&p).unwrap();
        let dev = TestKey::new();
        let id = dev.id();
        let zip = make_zip(&[
            ("manifest.json", br#"{"manifest_version":3,"name":"Prueba","version":"2.0","permissions":["tabs","storage"],"host_permissions":["<all_urls>"],"action":{"default_popup":"p.html"}}"#, true),
            ("p.html", b"<p>hola</p>", false),
        ]);
        let crx = make_crx(&[&dev], &zip, None, false);
        // Id distinto del pedido → rechazo y nada en disco.
        assert!(stage_bytes(&p, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", &crx).is_err());
        assert!(!p.join("ext-staging").join("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").exists());
        let s = stage_bytes(&p, &id, &crx).unwrap();
        assert_eq!(s.manifest.name, "Prueba");
        assert_eq!(s.warnings.len(), 2, "{:?}", s.warnings);
        assert!(s.installed_version.is_none());
        // La clave del manifiesto da el mismo id que el paquete.
        let key = s.manifest.key.clone().unwrap();
        assert_eq!(key, crate::ext::crx::base64(&dev.1));
        let dst = commit(&p, &s).unwrap();
        assert!(dst.join("p.html").is_file());
        assert_eq!(registry::list(&p).len(), 1);
        // Actualización: la versión anterior queda en ext-removed.
        let s2 = stage_bytes(&p, &id, &crx).unwrap();
        assert_eq!(s2.installed_version.as_deref(), Some("2.0"));
        commit(&p, &s2).unwrap();
        assert_eq!(std::fs::read_dir(p.join("ext-removed")).unwrap().count(), 1);
        // Paquete con una ruta peligrosa: se rechaza y no queda la carpeta de preparación.
        let evil = make_zip(&[("manifest.json", br#"{"name":"x","version":"1"}"#, false), ("../../fuera.txt", b"x", false)]);
        let crx = make_crx(&[&dev], &evil, None, false);
        assert!(stage_bytes(&p, &id, &crx).is_err());
        assert!(!p.join("fuera.txt").exists());
        assert_eq!(std::fs::read_dir(p.join("ext-staging")).unwrap().count(), 0);
        // Sin manifest.json.
        let crx = make_crx(&[&dev], &make_zip(&[("a.txt", b"x", false)]), None, false);
        assert!(stage_bytes(&p, &id, &crx).is_err());
        let _ = std::fs::remove_dir_all(&p);
    }

    #[test]
    fn versions() {
        assert!(newer("1.10", "1.9"));
        assert!(newer("4.9.135.1", "4.9.135"));
        assert!(!newer("4.9.135", "4.9.135.0"));
        assert!(!newer("1.0", "2"));
    }
}

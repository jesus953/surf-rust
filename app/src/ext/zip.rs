//! Lector ZIP mínimo para el archivo que va dentro de un CRX. El paquete es ajeno: se valida cada nombre (nada de
//! rutas absolutas, `..`, unidades, flujos alternativos de NTFS ni nombres reservados de Windows), se limitan el
//! número de entradas y el tamaño descomprimido, se rechazan cifrado, ZIP64 y enlaces simbólicos, y se comprueba el CRC.
use std::path::{Path, PathBuf};

pub const MAX_ENTRIES: usize = 20_000;
pub const MAX_TOTAL: u64 = 512 * 1024 * 1024;
pub const MAX_FILE: u64 = 128 * 1024 * 1024;

#[derive(Debug, PartialEq)]
pub enum ZipError {
    Format(&'static str),
    Unsafe(String),
    TooBig,
    Io(String),
}

impl std::fmt::Display for ZipError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ZipError::Format(s) => write!(f, "zip mal formado: {s}"),
            ZipError::Unsafe(s) => write!(f, "ruta no permitida en el paquete: {s}"),
            ZipError::TooBig => write!(f, "el paquete supera los límites de tamaño"),
            ZipError::Io(s) => write!(f, "error de disco: {s}"),
        }
    }
}

pub struct Entry {
    /// Ruta relativa validada (con `/`).
    pub name: String,
    pub dir: bool,
    method: u16,
    crc: u32,
    csize: u64,
    usize_: u64,
    data_at: usize,
}

fn u16_at(b: &[u8], i: usize) -> Result<u16, ZipError> {
    b.get(i..i + 2).map(|s| u16::from_le_bytes([s[0], s[1]])).ok_or(ZipError::Format("corto"))
}
fn u32_at(b: &[u8], i: usize) -> Result<u32, ZipError> {
    b.get(i..i + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]])).ok_or(ZipError::Format("corto"))
}

/// Valida un nombre de entrada y lo devuelve normalizado (sin barra final).
pub fn safe_name(raw: &str) -> Result<String, ZipError> {
    let bad = || ZipError::Unsafe(raw.chars().take(120).collect());
    let n = raw.replace('\\', "/");
    if n.starts_with('/') || n.contains('\0') || n.contains(':') {
        return Err(bad());
    }
    let n = n.trim_end_matches('/');
    if n.is_empty() {
        return Err(bad());
    }
    for c in n.split('/') {
        if c.is_empty() || c == "." || c == ".." || c.ends_with('.') || c.ends_with(' ') || c.chars().any(|ch| (ch as u32) < 0x20 || "<>\"|?*".contains(ch)) {
            return Err(bad());
        }
        let stem = c.split('.').next().unwrap_or("").to_ascii_uppercase();
        let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || ((stem.starts_with("COM") || stem.starts_with("LPT")) && stem.len() == 4 && stem.as_bytes()[3].is_ascii_digit());
        if reserved {
            return Err(bad());
        }
    }
    Ok(n.to_owned())
}

/// Lee el directorio central y valida todas las entradas (sin descomprimir nada todavía).
pub fn entries(b: &[u8]) -> Result<Vec<Entry>, ZipError> {
    // Fin del directorio central: está en los últimos 22 + 65535 bytes.
    let from = b.len().saturating_sub(22 + 65535);
    let eocd = (from..b.len().saturating_sub(21)).rev().find(|&i| b[i..i + 4] == [0x50, 0x4b, 0x05, 0x06]).ok_or(ZipError::Format("sin fin de directorio"))?;
    let (disk, cd_disk) = (u16_at(b, eocd + 4)?, u16_at(b, eocd + 6)?);
    let count = u16_at(b, eocd + 10)? as usize;
    let cd_size = u32_at(b, eocd + 12)? as usize;
    let cd_off = u32_at(b, eocd + 16)? as usize;
    if disk != 0 || cd_disk != 0 {
        return Err(ZipError::Format("multivolumen"));
    }
    if count == 0xFFFF || cd_off == 0xFFFF_FFFF || cd_size == 0xFFFF_FFFF {
        return Err(ZipError::Format("ZIP64 no admitido"));
    }
    if count > MAX_ENTRIES {
        return Err(ZipError::TooBig);
    }
    if cd_off.checked_add(cd_size).is_none_or(|e| e > eocd) {
        return Err(ZipError::Format("directorio fuera del archivo"));
    }
    let mut out: Vec<Entry> = Vec::with_capacity(count);
    let mut seen = std::collections::HashSet::new();
    let mut total = 0u64;
    let mut p = cd_off;
    for _ in 0..count {
        if u32_at(b, p)? != 0x0201_4b50 {
            return Err(ZipError::Format("cabecera central"));
        }
        let made_by = u16_at(b, p + 4)?;
        let flags = u16_at(b, p + 8)?;
        let method = u16_at(b, p + 10)?;
        let crc = u32_at(b, p + 16)?;
        let csize = u32_at(b, p + 20)? as u64;
        let usize_ = u32_at(b, p + 24)? as u64;
        let (nlen, xlen, clen) = (u16_at(b, p + 28)? as usize, u16_at(b, p + 30)? as usize, u16_at(b, p + 32)? as usize);
        let ext_attr = u32_at(b, p + 38)?;
        let local = u32_at(b, p + 42)? as usize;
        let raw = b.get(p + 46..p + 46 + nlen).ok_or(ZipError::Format("nombre"))?;
        p += 46 + nlen + xlen + clen;
        if flags & 1 != 0 {
            return Err(ZipError::Format("entrada cifrada"));
        }
        if csize == 0xFFFF_FFFF || usize_ == 0xFFFF_FFFF || local == 0xFFFF_FFFF {
            return Err(ZipError::Format("ZIP64 no admitido"));
        }
        let raw = String::from_utf8_lossy(raw).into_owned();
        let name = safe_name(&raw)?;
        // Enlace simbólico (atributos Unix en la parte alta).
        if made_by >> 8 == 3 && (ext_attr >> 16) & 0o170000 == 0o120000 {
            return Err(ZipError::Unsafe(name));
        }
        if !seen.insert(name.to_lowercase()) {
            return Err(ZipError::Unsafe(format!("{name} (repetida)")));
        }
        let dir = raw.ends_with('/') || raw.ends_with('\\');
        if !dir {
            if method != 0 && method != 8 {
                return Err(ZipError::Format("método de compresión no admitido"));
            }
            if usize_ > MAX_FILE {
                return Err(ZipError::TooBig);
            }
            total += usize_;
            if total > MAX_TOTAL {
                return Err(ZipError::TooBig);
            }
        }
        // Cabecera local: solo para saber dónde empiezan los datos.
        if u32_at(b, local)? != 0x0403_4b50 {
            return Err(ZipError::Format("cabecera local"));
        }
        let data_at = local + 30 + u16_at(b, local + 26)? as usize + u16_at(b, local + 28)? as usize;
        if data_at.checked_add(csize as usize).is_none_or(|e| e > cd_off) {
            return Err(ZipError::Format("datos fuera del archivo"));
        }
        out.push(Entry { name, dir, method, crc, csize, usize_, data_at });
    }
    Ok(out)
}

/// Contenido descomprimido de una entrada (comprobando tamaño y CRC).
pub fn read(b: &[u8], e: &Entry) -> Result<Vec<u8>, ZipError> {
    let raw = &b[e.data_at..e.data_at + e.csize as usize];
    let data = match e.method {
        0 => raw.to_vec(),
        8 => miniz_oxide::inflate::decompress_to_vec_with_limit(raw, e.usize_ as usize).map_err(|_| ZipError::Format("deflate"))?,
        _ => return Err(ZipError::Format("método")),
    };
    if data.len() as u64 != e.usize_ {
        return Err(ZipError::Format("tamaño descomprimido distinto del declarado"));
    }
    if crc32fast::hash(&data) != e.crc {
        return Err(ZipError::Format("CRC"));
    }
    Ok(data)
}

/// Lee una entrada por nombre (p. ej. `manifest.json`).
pub fn read_named(b: &[u8], list: &[Entry], name: &str) -> Result<Option<Vec<u8>>, ZipError> {
    match list.iter().find(|e| !e.dir && e.name == name) {
        Some(e) => read(b, e).map(Some),
        None => Ok(None),
    }
}

/// Descomprime todo en `dest` (que debe no existir o estar vacío). Cada ruta se vuelve a comprobar contra `dest`.
pub fn extract(b: &[u8], dest: &Path) -> Result<usize, ZipError> {
    let list = entries(b)?;
    let io = |e: std::io::Error| ZipError::Io(e.to_string());
    std::fs::create_dir_all(dest).map_err(io)?;
    let root = dest.canonicalize().map_err(io)?;
    let mut n = 0;
    for e in &list {
        let rel: PathBuf = e.name.split('/').collect();
        let path = root.join(&rel);
        if !path.starts_with(&root) {
            return Err(ZipError::Unsafe(e.name.clone()));
        }
        if e.dir {
            std::fs::create_dir_all(&path).map_err(io)?;
            continue;
        }
        let data = read(b, e)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(io)?;
            // Tras crear las carpetas, la ruta real sigue dentro (por si algo en disco apunta fuera).
            if !parent.canonicalize().map_err(io)?.starts_with(&root) {
                return Err(ZipError::Unsafe(e.name.clone()));
            }
        }
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&path).map_err(io)?;
        std::io::Write::write_all(&mut f, &data).map_err(io)?;
        n += 1;
    }
    Ok(n)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// ZIP sintético: (nombre, datos, deflate?). Para las pruebas de este módulo y de `crx`.
    pub fn make_zip(files: &[(&str, &[u8], bool)]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut cd = Vec::new();
        for (name, data, deflate) in files {
            let comp = if *deflate { miniz_oxide::deflate::compress_to_vec(data, 6) } else { data.to_vec() };
            let method: u16 = if *deflate { 8 } else { 0 };
            let crc = crc32fast::hash(data);
            let off = out.len() as u32;
            let mut h = Vec::new();
            h.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            h.extend_from_slice(&20u16.to_le_bytes());
            h.extend_from_slice(&0u16.to_le_bytes());
            h.extend_from_slice(&method.to_le_bytes());
            h.extend_from_slice(&[0; 4]);
            h.extend_from_slice(&crc.to_le_bytes());
            h.extend_from_slice(&(comp.len() as u32).to_le_bytes());
            h.extend_from_slice(&(data.len() as u32).to_le_bytes());
            h.extend_from_slice(&(name.len() as u16).to_le_bytes());
            h.extend_from_slice(&0u16.to_le_bytes());
            h.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&h);
            out.extend_from_slice(&comp);
            cd.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&method.to_le_bytes());
            cd.extend_from_slice(&[0; 4]);
            cd.extend_from_slice(&crc.to_le_bytes());
            cd.extend_from_slice(&(comp.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(data.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(name.len() as u16).to_le_bytes());
            cd.extend_from_slice(&[0; 8]);
            cd.extend_from_slice(&[0; 4]);
            cd.extend_from_slice(&off.to_le_bytes());
            cd.extend_from_slice(name.as_bytes());
        }
        let cd_off = out.len() as u32;
        out.extend_from_slice(&cd);
        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(cd.len() as u32).to_le_bytes());
        out.extend_from_slice(&cd_off.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    pub fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("surf-ext-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn extracts_good_zip() {
        let z = make_zip(&[("manifest.json", b"{\"name\":\"x\"}", true), ("js/a.js", b"console.log(1)", false), ("img/", b"", false)]);
        let d = tmp("good");
        assert_eq!(extract(&z, &d).unwrap(), 2);
        assert_eq!(std::fs::read(d.join("js").join("a.js")).unwrap(), b"console.log(1)");
        assert!(d.join("img").is_dir());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn rejects_traversal_and_absolute() {
        for bad in ["../evil.txt", "a/../../evil.txt", "/abs.txt", "\\abs.txt", "C:/x.txt", "c:x.txt", "a/b.txt:ads", "CON", "x/nul.txt", "a./b", "com1.js", "a//b"] {
            let z = make_zip(&[(bad, b"x", false)]);
            let d = tmp("bad");
            assert!(matches!(extract(&z, &d), Err(ZipError::Unsafe(_))), "{bad}");
            let _ = std::fs::remove_dir_all(&d);
        }
        // Mayúsculas/minúsculas: dos nombres que en Windows son el mismo archivo.
        let z = make_zip(&[("A.js", b"1", false), ("a.js", b"2", false)]);
        assert!(matches!(entries(&z), Err(ZipError::Unsafe(_))));
    }

    #[test]
    fn rejects_corruption_and_bombs() {
        let mut z = make_zip(&[("a.txt", b"hola hola hola", false)]);
        z[30 + 5] ^= 0xFF; // un byte de los datos → CRC distinto
        let list = entries(&z).unwrap();
        assert_eq!(read(&z, &list[0]), Err(ZipError::Format("CRC")));
        // Tamaño declarado menor que el real (bomba): el límite corta la descompresión.
        let big = vec![b'a'; 100_000];
        let mut z = make_zip(&[("b.txt", &big, true)]);
        let cd = z.len() - 22 - (46 + 5);
        z[cd + 24..cd + 28].copy_from_slice(&10u32.to_le_bytes());
        let list = entries(&z).unwrap();
        assert!(read(&z, &list[0]).is_err());
        assert!(entries(b"PK\x03\x04 basura").is_err());
        assert!(entries(&[]).is_err());
    }
}

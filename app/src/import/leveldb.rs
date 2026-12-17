//! Lector mínimo de LevelDB, solo lectura: no abre `LOCK`, no escribe nada y no necesita el comparador de la base
//! (IndexedDB usa uno propio, `idb_cmp1`), porque en vez de buscar recorre todos los registros vivos y se queda,
//! para cada clave, con el de mayor número de secuencia.
//!
//! Formatos (https://github.com/google/leveldb/tree/main/doc): `CURRENT` → `MANIFEST-N` (registro de ediciones de
//! versión: qué tablas `.ldb` están vivas y desde qué `.log` hay que leer) + tablas (bloques, opcionalmente Snappy)
//! + diario `.log` (lotes de escritura aún no volcados a tabla).
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Contenido vivo de una base: clave de usuario → valor.
pub type Entries = BTreeMap<Vec<u8>, Vec<u8>>;

const TABLE_MAGIC: u64 = 0xdb47_7524_8b80_fb57;
const BLOCK: usize = 32768;
/// Tope de tamaño de un archivo de la base que estamos dispuestos a cargar en memoria.
const MAX_FILE: u64 = 512 * 1024 * 1024;

pub fn varint(b: &[u8], p: &mut usize) -> Option<u64> {
    let mut v = 0u64;
    let mut shift = 0;
    loop {
        let c = *b.get(*p)?;
        *p += 1;
        v |= u64::from(c & 0x7f) << shift;
        if c & 0x80 == 0 {
            return Some(v);
        }
        shift += 7;
        if shift > 63 {
            return None;
        }
    }
}

fn slice<'a>(b: &'a [u8], p: &mut usize, n: usize) -> Option<&'a [u8]> {
    let end = p.checked_add(n)?;
    let s = b.get(*p..end)?;
    *p = end;
    Some(s)
}

fn prefixed<'a>(b: &'a [u8], p: &mut usize) -> Option<&'a [u8]> {
    let n = varint(b, p)? as usize;
    slice(b, p, n)
}

/// Registros lógicos de un archivo con formato de diario (el `.log` y el `MANIFEST`). Un final truncado se ignora.
fn log_records(data: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut cur: Option<Vec<u8>> = None;
    let mut pos = 0usize;
    while pos + 7 <= data.len() {
        let left = BLOCK - pos % BLOCK;
        if left < 7 {
            pos += left;
            continue;
        }
        let len = u16::from_le_bytes([data[pos + 4], data[pos + 5]]) as usize;
        let ty = data[pos + 6];
        if ty == 0 && len == 0 {
            // Relleno de ceros (bloque preasignado): saltar al siguiente bloque.
            pos += left;
            continue;
        }
        let start = pos + 7;
        let end = start + len;
        if end > data.len() || len > left - 7 {
            break;
        }
        let frag = &data[start..end];
        match ty {
            1 => {
                out.push(frag.to_vec());
                cur = None;
            }
            2 => cur = Some(frag.to_vec()),
            3 => {
                if let Some(c) = &mut cur {
                    c.extend_from_slice(frag);
                }
            }
            4 => {
                if let Some(mut c) = cur.take() {
                    c.extend_from_slice(frag);
                    out.push(c);
                }
            }
            _ => cur = None,
        }
        pos = end;
    }
    out
}

/// Lo que dice el MANIFEST: tablas vivas y número del primer diario que aún cuenta.
#[derive(Default, Debug)]
struct Version {
    tables: BTreeSet<u64>,
    log_number: u64,
    prev_log: u64,
}

fn parse_manifest(data: &[u8]) -> Option<Version> {
    let mut v = Version::default();
    for rec in log_records(data) {
        let b = &rec[..];
        let mut p = 0;
        while p < b.len() {
            match varint(b, &mut p)? {
                1 => {
                    prefixed(b, &mut p)?; // nombre del comparador
                }
                2 => v.log_number = varint(b, &mut p)?,
                9 => v.prev_log = varint(b, &mut p)?,
                3 | 4 => {
                    varint(b, &mut p)?; // siguiente número de archivo / última secuencia
                }
                5 => {
                    varint(b, &mut p)?;
                    prefixed(b, &mut p)?;
                }
                6 => {
                    varint(b, &mut p)?;
                    let n = varint(b, &mut p)?;
                    v.tables.remove(&n);
                }
                7 => {
                    varint(b, &mut p)?;
                    let n = varint(b, &mut p)?;
                    varint(b, &mut p)?;
                    prefixed(b, &mut p)?;
                    prefixed(b, &mut p)?;
                    v.tables.insert(n);
                }
                _ => return None,
            }
        }
    }
    Some(v)
}

fn read_block(data: &[u8], off: u64, size: u64) -> Result<Vec<u8>, String> {
    let (off, size) = (off as usize, size as usize);
    let end = off.checked_add(size).ok_or("bloque fuera de rango")?;
    let raw = data.get(off..end).ok_or("bloque fuera de rango")?;
    match data.get(end).copied() {
        Some(0) => Ok(raw.to_vec()),
        Some(1) => snap::raw::Decoder::new().decompress_vec(raw).map_err(|e| format!("snappy: {e}")),
        Some(t) => Err(format!("compresión de bloque no soportada ({t})")),
        None => Err("bloque sin tipo".into()),
    }
}

/// Recorre las entradas (clave, valor) de un bloque de tabla.
fn block_entries(block: &[u8], mut f: impl FnMut(&[u8], &[u8])) -> Result<(), String> {
    let n = block.len();
    if n < 4 {
        return Err("bloque demasiado corto".into());
    }
    let restarts = u32::from_le_bytes([block[n - 4], block[n - 3], block[n - 2], block[n - 1]]) as usize;
    let data_end = n.checked_sub(4 + restarts.checked_mul(4).ok_or("bloque dañado")?).ok_or("bloque dañado")?;
    let b = &block[..data_end];
    let mut p = 0;
    let mut key: Vec<u8> = Vec::new();
    while p < b.len() {
        let bad = || "entrada de bloque dañada".to_string();
        let shared = varint(b, &mut p).ok_or_else(bad)? as usize;
        let non_shared = varint(b, &mut p).ok_or_else(bad)? as usize;
        let vlen = varint(b, &mut p).ok_or_else(bad)? as usize;
        if shared > key.len() {
            return Err(bad());
        }
        key.truncate(shared);
        key.extend_from_slice(slice(b, &mut p, non_shared).ok_or_else(bad)?);
        let val = slice(b, &mut p, vlen).ok_or_else(bad)?;
        f(&key, val);
    }
    Ok(())
}

/// Entrada con su número de secuencia; `None` = borrado.
type Merged = BTreeMap<Vec<u8>, (u64, Option<Vec<u8>>)>;

fn put(m: &mut Merged, key: &[u8], seq: u64, val: Option<&[u8]>) {
    match m.get_mut(key) {
        Some(cur) if cur.0 > seq => {}
        Some(cur) => *cur = (seq, val.map(<[u8]>::to_vec)),
        None => {
            m.insert(key.to_vec(), (seq, val.map(<[u8]>::to_vec)));
        }
    }
}

fn read_table(data: &[u8], m: &mut Merged) -> Result<(), String> {
    if data.len() < 48 {
        return Err("tabla demasiado corta".into());
    }
    let footer = &data[data.len() - 48..];
    if u64::from_le_bytes(footer[40..48].try_into().map_err(|_| "pie")?) != TABLE_MAGIC {
        return Err("no es una tabla de LevelDB".into());
    }
    let mut p = 0;
    let bad = || "pie de tabla dañado".to_string();
    varint(footer, &mut p).ok_or_else(bad)?;
    varint(footer, &mut p).ok_or_else(bad)?;
    let ioff = varint(footer, &mut p).ok_or_else(bad)?;
    let isize = varint(footer, &mut p).ok_or_else(bad)?;
    let index = read_block(data, ioff, isize)?;
    let mut handles = Vec::new();
    block_entries(&index, |_, v| {
        let mut p = 0;
        if let (Some(o), Some(s)) = (varint(v, &mut p), varint(v, &mut p)) {
            handles.push((o, s));
        }
    })?;
    for (o, s) in handles {
        let block = read_block(data, o, s)?;
        block_entries(&block, |k, v| {
            // Clave interna = clave de usuario + 8 bytes (secuencia << 8 | tipo).
            if k.len() >= 8 {
                let (user, tail) = k.split_at(k.len() - 8);
                let t = u64::from_le_bytes(tail.try_into().unwrap_or([0; 8]));
                put(m, user, t >> 8, if t & 0xff == 1 { Some(v) } else { None });
            }
        })?;
    }
    Ok(())
}

fn read_log(data: &[u8], m: &mut Merged) {
    for rec in log_records(data) {
        if rec.len() < 12 {
            continue;
        }
        let seq = u64::from_le_bytes(rec[0..8].try_into().unwrap_or([0; 8]));
        let count = u32::from_le_bytes(rec[8..12].try_into().unwrap_or([0; 4])) as u64;
        let b = &rec[..];
        let mut p = 12;
        for i in 0..count {
            let Some(&ty) = b.get(p) else { break };
            p += 1;
            let Some(key) = prefixed(b, &mut p) else { break };
            match ty {
                1 => {
                    let Some(val) = prefixed(b, &mut p) else { break };
                    put(m, key, seq + i, Some(val));
                }
                0 => put(m, key, seq + i, None),
                _ => break,
            }
        }
    }
}

fn file_number(name: &str) -> Option<(u64, &str)> {
    let (stem, ext) = name.rsplit_once('.')?;
    Some((stem.parse().ok()?, ext))
}

fn read_file(path: &Path) -> Result<Vec<u8>, String> {
    let len = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?.len();
    if len > MAX_FILE {
        return Err(format!("{}: archivo demasiado grande", path.display()));
    }
    std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Lee una carpeta LevelDB entera y devuelve sus entradas vivas.
pub fn read_dir(dir: &Path) -> Result<Entries, String> {
    let mut tables: Vec<(u64, std::path::PathBuf)> = Vec::new();
    let mut logs: Vec<(u64, std::path::PathBuf)> = Vec::new();
    for e in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        match file_number(&name) {
            Some((n, "ldb" | "sst")) => tables.push((n, e.path())),
            Some((n, "log")) => logs.push((n, e.path())),
            _ => {}
        }
    }
    tables.sort();
    logs.sort();
    // El MANIFEST dice qué archivos cuentan; sin él (o si no se entiende) se leen todos: los números de secuencia
    // resuelven igualmente qué valor es el último, solo podría «resucitar» algo borrado y ya compactado.
    let version = std::fs::read_to_string(dir.join("CURRENT")).ok().and_then(|c| read_file(&dir.join(c.trim())).ok()).and_then(|d| parse_manifest(&d));
    let mut m = Merged::new();
    for (n, path) in &tables {
        if version.as_ref().is_some_and(|v| !v.tables.contains(n)) {
            continue;
        }
        read_table(&read_file(path)?, &mut m).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    for (n, path) in &logs {
        if version.as_ref().is_some_and(|v| *n < v.log_number && *n != v.prev_log) {
            continue;
        }
        read_log(&read_file(path)?, &mut m);
    }
    Ok(m.into_iter().filter_map(|(k, (_, v))| v.map(|v| (k, v))).collect())
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn put_varint(out: &mut Vec<u8>, mut v: u64) {
        while v >= 0x80 {
            out.push((v as u8) | 0x80);
            v >>= 7;
        }
        out.push(v as u8);
    }

    fn log_file(records: &[Vec<u8>]) -> Vec<u8> {
        // Como LevelDB: cada registro se parte en fragmentos que no cruzan bloques de 32 KiB
        // (1 = completo, 2 = primero, 3 = intermedio, 4 = último).
        let mut out = Vec::new();
        for r in records {
            let mut rest = &r[..];
            let mut first = true;
            loop {
                let left = BLOCK - out.len() % BLOCK;
                if left < 7 {
                    out.resize(out.len() + left, 0);
                    continue;
                }
                let n = rest.len().min(left - 7);
                let last = n == rest.len();
                let ty = match (first, last) {
                    (true, true) => 1,
                    (true, false) => 2,
                    (false, false) => 3,
                    (false, true) => 4,
                };
                out.extend_from_slice(&[0, 0, 0, 0]);
                out.extend_from_slice(&(n as u16).to_le_bytes());
                out.push(ty);
                out.extend_from_slice(&rest[..n]);
                rest = &rest[n..];
                first = false;
                if last {
                    break;
                }
            }
        }
        out
    }

    /// Lote de escritura: (clave, Some(valor)) o (clave, None) = borrado.
    pub fn batch(seq: u64, ops: &[(&[u8], Option<&[u8]>)]) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(&seq.to_le_bytes());
        b.extend_from_slice(&(ops.len() as u32).to_le_bytes());
        for (k, v) in ops {
            b.push(if v.is_some() { 1 } else { 0 });
            put_varint(&mut b, k.len() as u64);
            b.extend_from_slice(k);
            if let Some(v) = v {
                put_varint(&mut b, v.len() as u64);
                b.extend_from_slice(v);
            }
        }
        b
    }

    fn block(entries: &[(Vec<u8>, Vec<u8>)]) -> Vec<u8> {
        let mut b = Vec::new();
        for (k, v) in entries {
            put_varint(&mut b, 0);
            put_varint(&mut b, k.len() as u64);
            put_varint(&mut b, v.len() as u64);
            b.extend_from_slice(k);
            b.extend_from_slice(v);
        }
        b.extend_from_slice(&0u32.to_le_bytes());
        b.extend_from_slice(&1u32.to_le_bytes());
        b
    }

    fn internal(key: &[u8], seq: u64, ty: u8) -> Vec<u8> {
        let mut k = key.to_vec();
        k.extend_from_slice(&((seq << 8) | u64::from(ty)).to_le_bytes());
        k
    }

    /// Tabla de un solo bloque de datos; `snappy` comprime el bloque de datos.
    fn table(entries: &[(Vec<u8>, Vec<u8>)], snappy: bool) -> Vec<u8> {
        let mut out = Vec::new();
        let raw = block(entries);
        let (data, ty) = if snappy { (snap::raw::Encoder::new().compress_vec(&raw).unwrap(), 1u8) } else { (raw, 0u8) };
        let (doff, dsize) = (0u64, data.len() as u64);
        out.extend_from_slice(&data);
        out.push(ty);
        out.extend_from_slice(&[0; 4]);
        let meta = block(&[]);
        let (moff, msize) = (out.len() as u64, meta.len() as u64);
        out.extend_from_slice(&meta);
        out.push(0);
        out.extend_from_slice(&[0; 4]);
        let mut handle = Vec::new();
        put_varint(&mut handle, doff);
        put_varint(&mut handle, dsize);
        let index = block(&[(internal(b"\xff", 0, 1), handle)]);
        let (ioff, isize) = (out.len() as u64, index.len() as u64);
        out.extend_from_slice(&index);
        out.push(0);
        out.extend_from_slice(&[0; 4]);
        let mut footer = Vec::new();
        put_varint(&mut footer, moff);
        put_varint(&mut footer, msize);
        put_varint(&mut footer, ioff);
        put_varint(&mut footer, isize);
        footer.resize(40, 0);
        footer.extend_from_slice(&TABLE_MAGIC.to_le_bytes());
        out.extend_from_slice(&footer);
        out
    }

    /// Escribe una base de prueba que solo tiene diario (lo que deja LevelDB con pocos datos).
    pub fn write_log_db(dir: &Path, ops: &[(&[u8], Option<&[u8]>)]) {
        std::fs::create_dir_all(dir).unwrap();
        let mut edit = Vec::new();
        put_varint(&mut edit, 2);
        put_varint(&mut edit, 3);
        std::fs::write(dir.join("MANIFEST-000001"), log_file(&[edit])).unwrap();
        std::fs::write(dir.join("CURRENT"), "MANIFEST-000001\n").unwrap();
        std::fs::write(dir.join("000003.log"), log_file(&[batch(1, ops)])).unwrap();
    }

    #[test]
    fn tables_logs_and_manifest() {
        let dir = std::env::temp_dir().join(format!("surf-import-ldb-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // Tabla viva 5 (comprimida): a=1 (seq 1), b=2 (seq 2), c borrada (seq 7).
        std::fs::write(dir.join("000005.ldb"), table(&[(internal(b"a", 1, 1), b"1".to_vec()), (internal(b"b", 2, 1), b"2".to_vec()), (internal(b"c", 7, 0), vec![])], true)).unwrap();
        // Tabla obsoleta 4 (ya no está en el MANIFEST): z no debe aparecer.
        std::fs::write(dir.join("000004.ldb"), table(&[(internal(b"z", 3, 1), b"viejo".to_vec())], false)).unwrap();
        // Diario 6 (vivo): b=22 (seq 8), d=4 (seq 9), a borrada (seq 10). Diario 2 (obsoleto): y.
        std::fs::write(dir.join("000006.log"), log_file(&[batch(8, &[(b"b", Some(b"22")), (b"d", Some(b"4"))]), batch(10, &[(b"a", None)])])).unwrap();
        std::fs::write(dir.join("000002.log"), log_file(&[batch(1, &[(b"y", Some(b"viejo"))])])).unwrap();
        let mut e1 = Vec::new();
        put_varint(&mut e1, 1);
        put_varint(&mut e1, 4);
        e1.extend_from_slice(b"test");
        for n in [4u64, 5] {
            put_varint(&mut e1, 7);
            put_varint(&mut e1, 0);
            put_varint(&mut e1, n);
            put_varint(&mut e1, 100);
            put_varint(&mut e1, 1);
            e1.push(b'a');
            put_varint(&mut e1, 1);
            e1.push(b'z');
        }
        let mut e2 = Vec::new();
        put_varint(&mut e2, 6);
        put_varint(&mut e2, 0);
        put_varint(&mut e2, 4);
        put_varint(&mut e2, 2);
        put_varint(&mut e2, 6);
        std::fs::write(dir.join("MANIFEST-000007"), log_file(&[e1, e2])).unwrap();
        std::fs::write(dir.join("CURRENT"), "MANIFEST-000007\n").unwrap();
        let got = read_dir(&dir).unwrap();
        let want: Entries = [(b"b".to_vec(), b"22".to_vec()), (b"d".to_vec(), b"4".to_vec())].into_iter().collect();
        assert_eq!(got, want);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fragmented_log_record() {
        // Un registro partido en PRIMERO + ÚLTIMO.
        let b = batch(1, &[(b"k", Some(b"valor-largo"))]);
        let (h, t) = b.split_at(10);
        let mut f = Vec::new();
        for (ty, frag) in [(2u8, h), (4u8, t)] {
            f.extend_from_slice(&[0, 0, 0, 0]);
            f.extend_from_slice(&(frag.len() as u16).to_le_bytes());
            f.push(ty);
            f.extend_from_slice(frag);
        }
        let mut m = Merged::new();
        read_log(&f, &mut m);
        assert_eq!(m.get(&b"k"[..]).and_then(|v| v.1.clone()), Some(b"valor-largo".to_vec()));
    }
}

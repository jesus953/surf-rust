//! Lectura sin conexión de la IndexedDB de Surf (`HorizonDatabase`) y de su localStorage, directamente de las carpetas
//! LevelDB del perfil. Produce el mismo JSON que `tools/export-idb.js` (`{version, stores, localStorage}`), así la
//! importación no necesita un Surf abierto.
//!
//! Capas: LevelDB (`leveldb.rs`) → claves de IndexedDB (prefijo base/almacén/índice) → valor (varint de versión +
//! sobre de Blink + formato de serialización de V8) → `serde_json::Value`.
use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Map, Value};

use super::leveldb::{self, varint, Entries};

/// Resultado de leer la base: el JSON y cuántos registros no se pudieron descifrar.
pub struct Horizon {
    pub json: Value,
    pub unreadable: usize,
}

// ---------- claves de IndexedDB ----------

/// Prefijo de clave: (base, almacén, índice, longitud del prefijo).
fn key_prefix(k: &[u8]) -> Option<(u64, u64, u64, usize)> {
    let b = *k.first()?;
    let (a, o, i) = ((((b >> 5) & 7) + 1) as usize, (((b >> 2) & 7) + 1) as usize, ((b & 3) + 1) as usize);
    let le = |s: &[u8]| s.iter().rev().fold(0u64, |acc, &x| (acc << 8) | u64::from(x));
    let db = le(k.get(1..1 + a)?);
    let os = le(k.get(1 + a..1 + a + o)?);
    let idx = le(k.get(1 + a + o..1 + a + o + i)?);
    Some((db, os, idx, 1 + a + o + i))
}

fn utf16be(b: &[u8]) -> String {
    let units: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
    String::from_utf16_lossy(&units)
}

/// Cadena con longitud (en unidades UTF-16) delante.
fn string_with_length(b: &[u8], p: &mut usize) -> Option<String> {
    let n = (varint(b, p)? as usize).checked_mul(2)?;
    let s = b.get(*p..p.checked_add(n)?)?;
    *p += n;
    Some(utf16be(s))
}

fn value_varint(v: &[u8]) -> Option<u64> {
    let mut p = 0;
    varint(v, &mut p)
}

// ---------- deserializador de V8 ----------

struct De<'a> {
    b: &'a [u8],
    p: usize,
    v8_version: u64,
    /// Objetos ya leídos, por id (para las referencias `^`).
    objs: Vec<Option<Value>>,
    depth: u32,
}

/// Valor leído: `None` = `undefined` (se omite en objetos, como hace `JSON.stringify`).
type Js = Option<Value>;

impl<'a> De<'a> {
    fn byte(&mut self) -> Result<u8, String> {
        let c = *self.b.get(self.p).ok_or("fin de datos inesperado")?;
        self.p += 1;
        Ok(c)
    }
    fn peek(&self) -> Option<u8> {
        self.b.get(self.p).copied()
    }
    fn vint(&mut self) -> Result<u64, String> {
        varint(self.b, &mut self.p).ok_or_else(|| "varint dañado".to_string())
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self.p.checked_add(n).ok_or("longitud dañada")?;
        let s = self.b.get(self.p..end).ok_or("fin de datos inesperado")?;
        self.p = end;
        Ok(s)
    }
    fn double(&mut self) -> Result<f64, String> {
        let s = self.take(8)?;
        Ok(f64::from_le_bytes(s.try_into().map_err(|_| "doble")?))
    }
    fn skip_padding(&mut self) {
        while self.peek() == Some(0) {
            self.p += 1;
        }
    }
    fn new_id(&mut self) -> usize {
        self.objs.push(None);
        self.objs.len() - 1
    }
    fn done(&mut self, id: usize, v: Value) -> Js {
        self.objs[id] = Some(v.clone());
        Some(v)
    }

    fn string(&mut self, tag: u8) -> Result<String, String> {
        let n = self.vint()? as usize;
        let s = self.take(n)?;
        Ok(match tag {
            b'"' => s.iter().map(|&c| c as char).collect(),
            b'c' => String::from_utf16_lossy(&s.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()),
            _ => String::from_utf8_lossy(s).into_owned(),
        })
    }

    fn tagged_string(&mut self) -> Result<String, String> {
        self.skip_padding();
        match self.byte()? {
            t @ (b'"' | b'c' | b'S') => self.string(t),
            t => Err(format!("se esperaba una cadena, etiqueta {t:#x}")),
        }
    }

    /// Pares clave/valor hasta la etiqueta `end`.
    fn props(&mut self, end: u8) -> Result<Vec<(String, Js)>, String> {
        let mut out = Vec::new();
        loop {
            self.skip_padding();
            if self.peek() == Some(end) {
                self.p += 1;
                return Ok(out);
            }
            let key = match self.value()? {
                Some(Value::String(s)) => s,
                Some(Value::Number(n)) => n.to_string(),
                other => return Err(format!("clave de propiedad no válida: {}", other.map_or("undefined".into(), |v| v.to_string().chars().take(12).collect::<String>()))),
            };
            let val = self.value()?;
            out.push((key, val));
        }
    }

    fn number(f: f64) -> Value {
        if f.is_finite() && f.fract() == 0.0 && f.abs() < 9.0e15 {
            Value::from(f as i64)
        } else {
            serde_json::Number::from_f64(f).map_or(Value::Null, Value::Number)
        }
    }

    fn value(&mut self) -> Result<Js, String> {
        self.depth += 1;
        if self.depth > 200 {
            return Err("demasiada profundidad".into());
        }
        let r = self.value_inner();
        self.depth -= 1;
        r
    }

    fn value_inner(&mut self) -> Result<Js, String> {
        self.skip_padding();
        let tag = self.byte()?;
        Ok(match tag {
            b'_' => None,
            b'0' => Some(Value::Null),
            b'T' => Some(Value::Bool(true)),
            b'F' => Some(Value::Bool(false)),
            b'I' => {
                let z = self.vint()?;
                Some(Value::from(((z >> 1) as i64) ^ -((z & 1) as i64)))
            }
            b'U' => Some(Value::from(self.vint()?)),
            b'N' => Some(Self::number(self.double()?)),
            b'Z' => Some(self.bigint()?),
            t @ (b'"' | b'c' | b'S') => Some(Value::String(self.string(t)?)),
            b'o' => {
                let id = self.new_id();
                let props = self.props(b'{')?;
                self.vint()?;
                let mut m = Map::new();
                for (k, v) in props {
                    if let Some(v) = v {
                        m.insert(k, v);
                    }
                }
                self.done(id, Value::Object(m))
            }
            b'A' => {
                let id = self.new_id();
                let len = self.vint()? as usize;
                let mut arr = Vec::with_capacity(len.min(4096));
                for _ in 0..len {
                    self.skip_padding();
                    if self.peek() == Some(b'-') {
                        self.p += 1;
                        arr.push(Value::Null);
                    } else {
                        arr.push(self.value()?.unwrap_or(Value::Null));
                    }
                }
                self.props(b'$')?;
                self.vint()?;
                self.vint()?;
                self.done(id, Value::Array(arr))
            }
            b'a' => {
                let id = self.new_id();
                let len = self.vint()? as usize;
                let props = self.props(b'@')?;
                self.vint()?;
                self.vint()?;
                let mut arr = vec![Value::Null; len.min(1_000_000)];
                for (k, v) in props {
                    if let (Ok(i), Some(v)) = (k.parse::<usize>(), v) {
                        if i < arr.len() {
                            arr[i] = v;
                        }
                    }
                }
                self.done(id, Value::Array(arr))
            }
            b'D' => {
                let id = self.new_id();
                let ms = self.double()?;
                self.done(id, iso_date(ms).map_or(Value::Null, Value::String))
            }
            b'y' | b'x' => {
                let id = self.new_id();
                self.done(id, Value::Bool(tag == b'y'))
            }
            b'n' => {
                let id = self.new_id();
                let f = self.double()?;
                self.done(id, Self::number(f))
            }
            b'z' => {
                let id = self.new_id();
                let v = self.bigint()?;
                self.done(id, v)
            }
            b's' => {
                let id = self.new_id();
                let s = self.tagged_string()?;
                self.done(id, Value::String(s))
            }
            b'R' => {
                let id = self.new_id();
                self.tagged_string()?;
                self.vint()?;
                self.done(id, Value::Object(Map::new()))
            }
            b';' => {
                // Map → lista de pares [clave, valor].
                let id = self.new_id();
                let mut items = Vec::new();
                loop {
                    self.skip_padding();
                    if self.peek() == Some(b':') {
                        self.p += 1;
                        break;
                    }
                    let k = self.value()?.unwrap_or(Value::Null);
                    let v = self.value()?.unwrap_or(Value::Null);
                    items.push(Value::Array(vec![k, v]));
                }
                self.vint()?;
                self.done(id, Value::Array(items))
            }
            b'\'' => {
                let id = self.new_id();
                let mut items = Vec::new();
                loop {
                    self.skip_padding();
                    if self.peek() == Some(b',') {
                        self.p += 1;
                        break;
                    }
                    items.push(self.value()?.unwrap_or(Value::Null));
                }
                self.vint()?;
                self.done(id, Value::Array(items))
            }
            b'B' | b'~' => {
                // ArrayBuffer (y la vista que pueda seguirle): el contenido binario no nos interesa.
                let id = self.new_id();
                let n = self.vint()? as usize;
                if tag == b'~' {
                    self.vint()?;
                }
                self.take(n)?;
                if self.peek() == Some(b'V') {
                    self.p += 1;
                    self.byte()?;
                    self.vint()?;
                    self.vint()?;
                    if self.v8_version >= 14 {
                        self.vint()?;
                    }
                    self.new_id();
                }
                self.done(id, Value::Null)
            }
            b'^' => {
                let id = self.vint()? as usize;
                Some(self.objs.get(id).cloned().flatten().unwrap_or(Value::Null))
            }
            t => return Err(format!("etiqueta de V8 no soportada {t:#x}")),
        })
    }

    fn bigint(&mut self) -> Result<Value, String> {
        let bitfield = self.vint()?;
        let n = (bitfield >> 1) as usize;
        let digits = self.take(n)?;
        if n <= 8 {
            let mut v = 0u64;
            for (i, &d) in digits.iter().enumerate() {
                v |= u64::from(d) << (8 * i);
            }
            if v < (1 << 53) {
                let s = v as i64;
                return Ok(Value::from(if bitfield & 1 == 1 { -s } else { s }));
            }
        }
        Ok(Value::Null)
    }
}

/// Milisegundos desde 1970 → `2026-01-02T03:04:05.678Z` (como `Date.prototype.toISOString`).
pub fn iso_date(ms: f64) -> Option<String> {
    if !ms.is_finite() || ms.abs() > 8.64e15 {
        return None;
    }
    let ms = ms as i64;
    let (days, rem) = (ms.div_euclid(86_400_000), ms.rem_euclid(86_400_000));
    // Días → fecha civil (algoritmo de Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    Some(format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z", rem / 3_600_000, rem / 60_000 % 60, rem / 1000 % 60, rem % 1000))
}

/// Qué hay en el valor de un registro de IndexedDB.
enum Wire<'a> {
    /// Datos serializados (ya sin sobre) y versión de V8.
    Inline(&'a [u8], u64),
    /// El valor real está en un archivo de blob (valores de más de 64 KiB): índice dentro de los blobs del registro.
    Blob(u64),
}

/// Quita el varint de versión de IndexedDB y el sobre de Blink (`FF <versión>` [+ `FE` + 12 bytes] + `FF <versión V8>`).
fn unwrap_value(v: &[u8], has_idb_version: bool) -> Result<Wire<'_>, String> {
    let mut p = 0;
    if has_idb_version {
        varint(v, &mut p).ok_or("valor vacío")?;
    }
    let mut v8_version = 0;
    if v.get(p) == Some(&0xff) {
        p += 1;
        let blink = varint(v, &mut p).ok_or("sobre dañado")?;
        if blink == 17 && v.get(p) == Some(&1) {
            p += 1;
            varint(v, &mut p).ok_or("sobre dañado")?;
            return Ok(Wire::Blob(varint(v, &mut p).ok_or("sobre dañado")?));
        }
        v8_version = blink;
        if v.get(p) == Some(&0xfe) {
            p += 13;
        }
        if v.get(p) == Some(&0xff) {
            p += 1;
            v8_version = varint(v, &mut p).ok_or("sobre dañado")?;
        }
    }
    Ok(Wire::Inline(v.get(p..).ok_or("sobre dañado")?, v8_version))
}

fn deserialize(data: &[u8], v8_version: u64) -> Result<Value, String> {
    let mut de = De { b: data, p: 0, v8_version, objs: Vec::new(), depth: 0 };
    Ok(de.value()?.unwrap_or(Value::Null))
}

/// Número de blob del objeto externo `index` de un registro (entrada de índice 3 del almacén).
fn blob_number(entry: &[u8], index: u64) -> Option<u64> {
    let mut p = 0;
    for i in 0..=index {
        let ty = *entry.get(p)?;
        p += 1;
        if ty > 1 {
            return None;
        }
        let number = varint(entry, &mut p)?;
        if i == index {
            return Some(number);
        }
        string_with_length(entry, &mut p)?;
        if ty == 1 {
            // Archivo: nombre (+ tamaño y fecha en las versiones nuevas); no sabemos saltarlo con seguridad.
            return None;
        }
        varint(entry, &mut p)?;
    }
    None
}

fn decode_record(raw: &[u8], blob_entry: Option<&Vec<u8>>, blob_dir: &Path, db_id: u64) -> Result<Value, String> {
    match unwrap_value(raw, true)? {
        Wire::Inline(data, ver) => deserialize(data, ver),
        Wire::Blob(index) => {
            let number = blob_entry.and_then(|e| blob_number(e, index)).ok_or("valor en blob sin localizar")?;
            let path = blob_dir.join(format!("{db_id:x}")).join(format!("{:02x}", (number & 0xff00) >> 8)).join(format!("{number:x}"));
            let bytes = std::fs::read(&path).map_err(|e| format!("blob: {e}"))?;
            match unwrap_value(&bytes, false)? {
                Wire::Inline(data, ver) => deserialize(data, ver),
                Wire::Blob(_) => Err("blob anidado".into()),
            }
        }
    }
}

/// Lee una base de IndexedDB por nombre: versión de usuario y almacenes → filas.
pub fn read_database(leveldb_dir: &Path, name: &str) -> Result<(u64, BTreeMap<String, Vec<Value>>, usize), String> {
    let entries = leveldb::read_dir(leveldb_dir)?;
    read_database_from(&entries, leveldb_dir, name)
}

fn read_database_from(entries: &Entries, leveldb_dir: &Path, name: &str) -> Result<(u64, BTreeMap<String, Vec<Value>>, usize), String> {
    // 1) Id de la base: clave global 201 (origen, nombre) → id.
    let mut db_id = None;
    for (k, v) in entries {
        let Some((0, 0, 0, n)) = key_prefix(k) else { continue };
        if k.get(n) != Some(&201) {
            continue;
        }
        let mut p = n + 1;
        let (Some(_origin), Some(db_name)) = (string_with_length(k, &mut p), string_with_length(k, &mut p)) else { continue };
        if db_name == name {
            db_id = value_varint(v);
        }
    }
    let db_id = db_id.ok_or_else(|| format!("no existe la base «{name}»"))?;
    // 2) Metadatos: versión de usuario (tipo 4) y nombres de los almacenes (tipo 50, almacén, 0).
    let mut version = 0;
    let mut stores: BTreeMap<u64, String> = BTreeMap::new();
    for (k, v) in entries {
        let Some((db, 0, 0, n)) = key_prefix(k) else { continue };
        if db != db_id {
            continue;
        }
        match k.get(n) {
            Some(4) if k.len() == n + 1 => version = value_varint(v).unwrap_or(0),
            Some(50) => {
                let mut p = n + 1;
                if let Some(os) = varint(k, &mut p) {
                    if k.get(p) == Some(&0) && k.len() == p + 1 {
                        stores.insert(os, utf16be(v));
                    }
                }
            }
            _ => {}
        }
    }
    // 3) Filas: (base, almacén, 1, clave) → valor; (base, almacén, 3, clave) → blobs del registro.
    let blob_dir = {
        let s = leveldb_dir.to_string_lossy();
        std::path::PathBuf::from(match s.strip_suffix(".leveldb") {
            Some(base) => format!("{base}.blob"),
            None => format!("{s}.blob"),
        })
    };
    let mut out: BTreeMap<String, Vec<Value>> = stores.values().map(|n| (n.clone(), Vec::new())).collect();
    let mut unreadable = 0;
    for (k, v) in entries {
        let Some((db, os, 1, n)) = key_prefix(k) else { continue };
        if db != db_id {
            continue;
        }
        let Some(store) = stores.get(&os) else { continue };
        let blob_entry = {
            // Misma clave con índice 3 (el prefijo tiene la misma forma: solo cambia el último número).
            let mut bk = k.clone();
            bk[n - 1] = 3;
            entries.get(&bk)
        };
        match decode_record(v, blob_entry, &blob_dir, db_id) {
            Ok(val) => out.entry(store.clone()).or_default().push(val),
            Err(_) => unreadable += 1,
        }
    }
    Ok((version, out, unreadable))
}

// ---------- localStorage ----------

fn ls_string(b: &[u8]) -> Option<String> {
    let (&enc, rest) = b.split_first()?;
    Some(match enc {
        0 => String::from_utf16_lossy(&rest.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()),
        1 => rest.iter().map(|&c| c as char).collect(),
        _ => return None,
    })
}

/// localStorage por origen: `_<origen>\0<clave>` → valor (primer byte: 0 = UTF-16LE, 1 = Latin-1).
pub fn read_local_storage(leveldb_dir: &Path) -> Result<BTreeMap<String, BTreeMap<String, String>>, String> {
    let entries = leveldb::read_dir(leveldb_dir)?;
    let mut out: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for (k, v) in &entries {
        if k.first() != Some(&b'_') {
            continue;
        }
        let Some(nul) = k.iter().position(|&c| c == 0) else { continue };
        let origin = String::from_utf8_lossy(&k[1..nul]).into_owned();
        if let (Some(key), Some(val)) = (ls_string(&k[nul + 1..]), ls_string(v)) {
            out.entry(origin).or_default().insert(key, val);
        }
    }
    Ok(out)
}

/// Carpetas del perfil de Surf donde vive la interfaz (sesión `surf-app-session`, origen `file://`).
pub fn horizon_paths(userdata: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let part = userdata.join("Partitions").join("surf-app-session");
    (part.join("IndexedDB").join("file__0.indexeddb.leveldb"), part.join("Local Storage").join("leveldb"))
}

/// Lee `HorizonDatabase` + localStorage de dos carpetas LevelDB (normalmente copias instantáneas de las del perfil:
/// ver `snapshot::snapshot_leveldb`). No escribe nada en ellas.
pub fn read_horizon_from(idb: &Path, ls: &Path) -> Result<Horizon, String> {
    let (version, stores, unreadable) = read_database(idb, "HorizonDatabase")?;
    let mut local = Map::new();
    if let Ok(all) = read_local_storage(ls) {
        // El origen de la interfaz es `file://`; por si cambiara, el que tenga las claves de Surf.
        let pick = all.get("file://").or_else(|| all.values().find(|m| m.contains_key("activeTabId") || m.contains_key("active-surf-scope")));
        if let Some(m) = pick {
            for (k, v) in m {
                local.insert(k.clone(), Value::String(v.clone()));
            }
        }
    }
    let stores: Map<String, Value> = stores.into_iter().map(|(k, v)| (k, Value::Array(v))).collect();
    let mut json = Map::new();
    json.insert("version".into(), Value::from(version));
    json.insert("stores".into(), Value::Object(stores));
    json.insert("localStorage".into(), Value::Object(local));
    Ok(Horizon { json: Value::Object(json), unreadable })
}

/// Como [`read_horizon_from`], directamente sobre un perfil (solo para perfiles que nadie está usando: pruebas).
#[cfg(test)]
pub fn read_horizon(userdata: &Path) -> Result<Horizon, String> {
    let (idb, ls) = horizon_paths(userdata);
    read_horizon_from(&idb, &ls)
}

#[cfg(test)]
pub mod tests {
    use super::super::leveldb::tests::{put_varint, write_log_db};
    use super::*;

    fn utf16be_bytes(s: &str) -> Vec<u8> {
        s.encode_utf16().flat_map(u16::to_be_bytes).collect()
    }
    fn swl(s: &str) -> Vec<u8> {
        let mut o = Vec::new();
        put_varint(&mut o, s.encode_utf16().count() as u64);
        o.extend(utf16be_bytes(s));
        o
    }
    fn one(s: &str) -> Vec<u8> {
        let mut o = vec![b'"'];
        put_varint(&mut o, s.len() as u64);
        o.extend_from_slice(s.as_bytes());
        o
    }
    fn two(s: &str) -> Vec<u8> {
        let u: Vec<u8> = s.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let mut o = vec![b'c'];
        put_varint(&mut o, u.len() as u64);
        o.extend(u);
        o
    }

    /// Serializa un valor JSON con el formato de V8 (lo justo para fabricar filas de prueba).
    pub fn v8_encode(v: &Value, o: &mut Vec<u8>) {
        match v {
            Value::Null => o.push(b'0'),
            Value::Bool(b) => o.push(if *b { b'T' } else { b'F' }),
            Value::Number(n) => match n.as_i64().filter(|i| i32::try_from(*i).is_ok()) {
                Some(i) => {
                    o.push(b'I');
                    put_varint(o, ((i << 1) ^ (i >> 63)) as u64);
                }
                None => {
                    o.push(b'N');
                    o.extend(n.as_f64().unwrap_or(0.0).to_le_bytes());
                }
            },
            Value::String(s) => o.extend(if s.is_ascii() { one(s) } else { two(s) }),
            Value::Array(a) => {
                o.push(b'A');
                put_varint(o, a.len() as u64);
                for x in a {
                    v8_encode(x, o);
                }
                o.push(b'$');
                put_varint(o, 0);
                put_varint(o, a.len() as u64);
            }
            Value::Object(m) => {
                o.push(b'o');
                for (k, x) in m {
                    o.extend(one(k));
                    v8_encode(x, o);
                }
                o.push(b'{');
                put_varint(o, m.len() as u64);
            }
        }
    }

    /// Escribe en `root` (un perfil de Surf de mentira) la IndexedDB «HorizonDatabase» con los almacenes dados
    /// (cada fila necesita un `id` de texto) y el localStorage de la interfaz.
    pub fn write_horizon(root: &Path, version: u8, stores: &[(&str, Vec<Value>)], local: &[(&str, &str)]) {
        let (idb, ls) = horizon_paths(root);
        let mut ops: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
        let mut global = vec![0, 0, 0, 0, 201];
        global.extend(swl("file__0@1"));
        global.extend(swl("HorizonDatabase"));
        ops.push((global, vec![1]));
        ops.push((vec![0, 1, 0, 0, 4], vec![version]));
        for (i, (name, rows)) in stores.iter().enumerate() {
            let os = i as u8 + 1;
            ops.push((vec![0, 1, 0, 0, 50, os, 0], utf16be_bytes(name)));
            for row in rows {
                let mut k = vec![0, 1, os, 1, 1];
                k.extend(swl(row["id"].as_str().unwrap()));
                let mut v8 = Vec::new();
                v8_encode(row, &mut v8);
                ops.push((k, envelope(&v8)));
            }
        }
        let refs: Vec<(&[u8], Option<&[u8]>)> = ops.iter().map(|(k, v)| (k.as_slice(), Some(v.as_slice()))).collect();
        write_log_db(&idb, &refs);
        let ls_ops: Vec<(Vec<u8>, Vec<u8>)> = local
            .iter()
            .map(|(k, v)| {
                let mut key = b"_file://\0\x01".to_vec();
                key.extend(k.as_bytes());
                let mut val = vec![1u8];
                val.extend(v.as_bytes());
                (key, val)
            })
            .collect();
        let refs: Vec<(&[u8], Option<&[u8]>)> = ls_ops.iter().map(|(k, v)| (k.as_slice(), Some(v.as_slice()))).collect();
        write_log_db(&ls, &refs);
    }

    #[test]
    fn test_writer_round_trips_through_the_reader() {
        let root = std::env::temp_dir().join(format!("surf-import-idbw-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let row = serde_json::json!({"id": "a", "title": "Señal ✓", "index": 1797162066948i64, "n": -7, "ok": true, "nada": null, "items": [{"x": 1.5}, "s"]});
        write_horizon(&root, 80, &[("desktop", vec![]), ("tabs", vec![row.clone()])], &[("active-surf-scope", "ctx")]);
        let h = read_horizon(&root).unwrap();
        assert_eq!(h.unreadable, 0);
        assert_eq!(h.json["version"], 80);
        assert_eq!(h.json["stores"]["tabs"][0], row);
        assert_eq!(h.json["stores"]["desktop"], serde_json::json!([]));
        assert_eq!(h.json["localStorage"]["active-surf-scope"], "ctx");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Sobre real de Chromium 138: varint de versión de IDB, `FF 15`, `FE` + 12 bytes, `FF 0F`, datos.
    fn envelope(v8: &[u8]) -> Vec<u8> {
        let mut o = vec![0x02, 0xff, 0x15, 0xfe];
        o.extend_from_slice(&[0; 12]);
        o.extend_from_slice(&[0xff, 0x0f]);
        o.extend_from_slice(v8);
        o
    }

    /// {id:"t1", title:"Café ☕", pinned:true, index:3, n:-2, f:1.5, u:undefined, z:null, list:[1,"a",<hueco>], when:Date, self:^lista}
    fn sample_object() -> Vec<u8> {
        let mut o = vec![b'o'];
        o.extend(one("id"));
        o.extend(one("t1"));
        o.extend(one("title"));
        o.extend(two("Café ☕"));
        o.extend(one("pinned"));
        o.push(b'T');
        o.extend(one("index"));
        o.extend([b'I', 6]);
        o.extend(one("n"));
        o.extend([b'I', 3]);
        o.extend(one("f"));
        o.push(b'N');
        o.extend(1.5f64.to_le_bytes());
        o.extend(one("u"));
        o.push(b'_');
        o.extend(one("z"));
        o.push(b'0');
        o.extend(one("list"));
        o.extend([b'A', 3, b'I', 2]);
        o.extend(one("a"));
        o.push(b'-');
        o.extend([b'$', 0, 3]);
        o.extend(one("when"));
        o.push(b'D');
        o.extend(1_700_000_000_123f64.to_le_bytes());
        o.extend(one("again"));
        o.extend([b'^', 1]);
        o.extend([b'{', 11]);
        o
    }

    #[test]
    fn v8_object() {
        let raw = envelope(&sample_object());
        let Wire::Inline(data, ver) = unwrap_value(&raw, true).unwrap() else { panic!("inline") };
        assert_eq!(ver, 15);
        let v = deserialize(data, ver).unwrap();
        assert_eq!(
            v,
            serde_json::json!({"id":"t1","title":"Café ☕","pinned":true,"index":3,"n":-2,"f":1.5,"z":null,"list":[1,"a",null],"when":"2023-11-14T22:13:20.123Z","again":[1,"a",null]})
        );
    }

    #[test]
    fn iso_dates() {
        assert_eq!(iso_date(0.0).unwrap(), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso_date(951_782_400_000.0).unwrap(), "2000-02-29T00:00:00.000Z");
        assert_eq!(iso_date(-1.0).unwrap(), "1969-12-31T23:59:59.999Z");
    }

    #[test]
    fn database_and_local_storage_from_leveldb() {
        let root = std::env::temp_dir().join(format!("surf-import-idb-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (idb, ls) = horizon_paths(&root);
        // Base 1 = «Otra», base 2 = «HorizonDatabase» con el almacén 1 = «tabs».
        let global = |name: &str| {
            let mut k = vec![0, 0, 0, 0, 201];
            k.extend(swl("file__0@1"));
            k.extend(swl(name));
            k
        };
        let meta = |db: u8, rest: &[u8]| {
            let mut k = vec![0, db, 0, 0];
            k.extend_from_slice(rest);
            k
        };
        let row = |db: u8, os: u8, idx: u8, key: &str| {
            let mut k = vec![0, db, os, idx, 1];
            k.extend(swl(key));
            k
        };
        let (g1, g2) = (global("Otra"), global("HorizonDatabase"));
        let (ver, store_name, other_store) = (meta(2, &[4]), meta(2, &[50, 1, 0]), meta(1, &[50, 1, 0]));
        let (r1, r2, r_other, r_deleted, r_bad) = (row(2, 1, 1, "t1"), row(2, 1, 1, "t2"), row(1, 1, 1, "x"), row(2, 1, 1, "gone"), row(2, 1, 1, "bad"));
        let exists = row(2, 1, 2, "t1");
        let good = envelope(&sample_object());
        let bad = envelope(&[b'\\', 1, 2, 3]);
        let (tabs_name, other_name) = (utf16be_bytes("tabs"), utf16be_bytes("cosas"));
        write_log_db(
            &idb,
            &[
                (&g1, Some(&[1])),
                (&g2, Some(&[2])),
                (&ver, Some(&[70])),
                (&store_name, Some(&tabs_name)),
                (&other_store, Some(&other_name)),
                (&r_deleted, Some(&good)),
                (&r1, Some(&good)),
                (&r2, Some(&good)),
                (&r_other, Some(&good)),
                (&exists, Some(&[1])),
                (&r_bad, Some(&bad)),
                (&r_deleted, None),
            ],
        );
        let mut k_latin = b"_file://\0\x01activeTabId".to_vec();
        let v_latin = b"\x01abc".to_vec();
        let mut k_utf16 = b"_file://\0\x00".to_vec();
        k_utf16.extend("ñ".encode_utf16().flat_map(u16::to_le_bytes));
        let mut v_utf16 = vec![0u8];
        v_utf16.extend("€uro".encode_utf16().flat_map(u16::to_le_bytes));
        let k_other = b"_https://example.test\0\x01k".to_vec();
        write_log_db(&ls, &[(&k_latin, Some(&v_latin)), (&k_utf16, Some(&v_utf16)), (&k_other, Some(b"\x01v")), (b"VERSION", Some(b"1")), (b"META:file://", Some(b"\x08\x01"))]);
        k_latin.clear();

        let h = read_horizon(&root).unwrap();
        assert_eq!(h.unreadable, 1);
        assert_eq!(h.json["version"], 70);
        assert_eq!(h.json["stores"]["tabs"].as_array().map(Vec::len), Some(2));
        assert_eq!(h.json["stores"]["tabs"][0]["title"], "Café ☕");
        assert_eq!(h.json["localStorage"], serde_json::json!({"activeTabId":"abc","ñ":"€uro"}));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn blob_wrapped_value_is_detected() {
        // FF 11 01 <tamaño> <índice>: el valor real está en un archivo de blob.
        let raw = [0x02, 0xff, 0x11, 0x01, 0x90, 0x01, 0x00];
        assert!(matches!(unwrap_value(&raw, true), Ok(Wire::Blob(0))));
        // Entrada de blobs: tipo 0, número 5, tipo MIME "" y tamaño.
        assert_eq!(blob_number(&[0, 5, 0, 0x90, 0x01], 0), Some(5));
    }

    /// Perfil de desarrollo (copia del perfil real) y exportación hecha con CDP de ese mismo perfil.
    fn dev_profile() -> Option<std::path::PathBuf> {
        let p = std::env::var_os("SURF_IMPORT_TEST_PROFILE").map(std::path::PathBuf::from).or_else(|| std::env::var_os("LOCALAPPDATA").map(|l| std::path::PathBuf::from(l).join("Temp").join("s60").join("Surf")))?;
        p.join("Partitions").is_dir().then_some(p)
    }

    /// Ordena las filas por `id` para comparar con independencia del orden de lectura.
    fn by_id(v: &Value) -> Vec<Value> {
        let mut rows = v.as_array().cloned().unwrap_or_default();
        rows.sort_by_key(|r| r["id"].as_str().unwrap_or_default().to_owned());
        rows
    }

    /// El lector sin conexión debe dar los mismos escritorios y pestañas que la exportación por CDP
    /// (`run/import/horizon-idb.json`). No imprime contenido: solo recuentos y nombres de campo.
    #[test]
    fn offline_reader_matches_cdp_export() {
        let Some(profile) = dev_profile() else {
            eprintln!("sin perfil de desarrollo: prueba omitida");
            return;
        };
        let oracle_path = std::env::var_os("SURF_IMPORT_TEST_ORACLE").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from("../run/import/horizon-idb.json"));
        let Ok(text) = std::fs::read_to_string(&oracle_path) else {
            eprintln!("sin exportación de referencia: prueba omitida");
            return;
        };
        let oracle: Value = serde_json::from_str(&text).unwrap();
        // Copia instantánea: el perfil de desarrollo solo se lee.
        let tmp = crate::import::snapshot::TempDir::new(&std::env::temp_dir(), "idb-oracle").unwrap();
        let (idb, ls) = horizon_paths(&profile);
        let (idb_copy, ls_copy) = (tmp.path().join("idb.leveldb"), tmp.path().join("ls"));
        crate::import::snapshot::snapshot_leveldb(&idb, &idb_copy).unwrap();
        crate::import::snapshot::snapshot_leveldb(&ls, &ls_copy).unwrap();
        let blob_src = idb.with_file_name("file__0.indexeddb.blob");
        if blob_src.is_dir() {
            for (rel, _) in crate::import::snapshot::walk(&blob_src).unwrap() {
                crate::import::snapshot::copy_file(&blob_src.join(&rel), &tmp.path().join("idb.blob").join(&rel), |_| {}).unwrap();
            }
        }
        let h = read_horizon_from(&idb_copy, &ls_copy).unwrap();
        assert_eq!(h.unreadable, 0, "registros ilegibles");
        // Momento de la exportación de referencia (fecha del archivo), en el formato de las fechas de Surf.
        let exported = std::fs::metadata(&oracle_path).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).and_then(|d| iso_date(d.as_millis() as f64)).unwrap();
        assert_eq!(h.json["version"], oracle["version"]);
        let names = |v: &Value| v["stores"].as_object().map(|m| m.keys().cloned().collect::<std::collections::BTreeSet<_>>()).unwrap_or_default();
        assert_eq!(names(&h.json), names(&oracle), "almacenes");
        for store in ["desktop", "tabs"] {
            let (mine, theirs) = (by_id(&h.json["stores"][store]), by_id(&oracle["stores"][store]));
            eprintln!("{store}: {} filas (referencia {})", mine.len(), theirs.len());
            // El perfil de desarrollo siguió usándose después de la exportación: se admiten filas creadas más tarde
            // (las fechas ISO ordenan como texto); todas las de la referencia deben seguir estando.
            let extra: Vec<&Value> = mine.iter().filter(|r| !theirs.iter().any(|o| o["id"] == r["id"])).collect();
            assert!(extra.iter().all(|r| r["createdAt"].as_str().is_some_and(|c| c > exported.as_str())), "filas de más en {store} que no son posteriores a la exportación");
            eprintln!("{store}: {} filas creadas después de la exportación", extra.len());
            let mine: Vec<Value> = mine.iter().filter(|r| theirs.iter().any(|o| o["id"] == r["id"])).cloned().collect();
            assert_eq!(mine.len(), theirs.len(), "faltan filas de {store}");
            let mut newer = 0;
            for (a, b) in mine.iter().zip(&theirs) {
                // Sin enseñar valores: qué campos difieren.
                let keys: std::collections::BTreeSet<_> = a.as_object().into_iter().chain(b.as_object()).flat_map(|m| m.keys().cloned()).collect();
                let diff: Vec<_> = keys.into_iter().filter(|k| a.get(k) != b.get(k)).collect();
                // El perfil de desarrollo siguió usándose después de la exportación: se admite que `updatedAt` sea
                // posterior (las fechas ISO ordenan como texto); cualquier otro campo debe ser idéntico.
                if diff == ["updatedAt"] && a["updatedAt"].as_str() > b["updatedAt"].as_str() {
                    newer += 1;
                    continue;
                }
                assert!(diff.is_empty(), "fila distinta en {store}: campos {diff:?}");
            }
            eprintln!("{store}: {newer} filas con `updatedAt` posterior a la referencia, el resto idénticas");
            assert!(newer <= 1, "demasiadas filas tocadas después de la exportación en {store}");
        }
        for store in names(&oracle) {
            if store != "tabs" && store != "desktop" {
                assert_eq!(h.json["stores"][&store].as_array().map(Vec::len), oracle["stores"][&store].as_array().map(Vec::len), "filas de {store}");
            }
        }
        // localStorage: las mismas claves; se comparan los valores de las que describen el estado de la interfaz.
        let keys = |v: &Value| v["localStorage"].as_object().map(|m| m.keys().cloned().collect::<std::collections::BTreeSet<_>>()).unwrap_or_default();
        assert_eq!(keys(&h.json), keys(&oracle), "claves de localStorage");
        let differing: Vec<_> = keys(&oracle).into_iter().filter(|k| h.json["localStorage"][k] != oracle["localStorage"][k]).collect();
        eprintln!("localStorage: {} claves, distintas de la referencia: {differing:?}", keys(&oracle).len());
        for k in ["active-surf-scope", "last-used-scopes", "opened-desktops"] {
            assert_eq!(h.json["localStorage"][k], oracle["localStorage"][k], "localStorage[{k}]");
        }
    }
}

//! Secretos de los ajustes (claves de API): en memoria como texto, en disco cifrados con DPAPI (solo los puede leer
//! el mismo usuario de Windows). Nunca se imprimen: `Debug` los enmascara.
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB};

const PREFIX: &str = "dpapi:";
/// No mostrar interfaz del sistema al cifrar o descifrar.
const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(s: impl Into<String>) -> Self {
        Self(s.into())
    }
    /// El texto en claro. Úsalo solo para enviarlo al proveedor; no lo escribas en registros.
    pub fn expose(&self) -> &str {
        &self.0
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_empty() { "Secret(vacío)" } else { "Secret(***)" })
    }
}

fn dpapi(data: &[u8], protect: bool) -> Option<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        if protect {
            CryptProtectData(&input, windows::core::PCWSTR::null(), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()?;
        } else {
            CryptUnprotectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()?;
        }
        if out.pbData.is_null() {
            return None;
        }
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out.pbData as *mut _)));
        Some(v)
    }
}

fn to_hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn from_hex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 || !s.is_ascii() {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

impl Serialize for Secret {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        if self.0.is_empty() {
            return s.serialize_str("");
        }
        match dpapi(self.0.as_bytes(), true) {
            Some(blob) => s.serialize_str(&format!("{PREFIX}{}", to_hex(&blob))),
            // Sin DPAPI no se guarda nada: mejor perder la clave que dejarla en claro en el disco.
            None => s.serialize_str(""),
        }
    }
}

impl<'de> Deserialize<'de> for Secret {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(d).unwrap_or_default();
        Ok(match raw.strip_prefix(PREFIX) {
            Some(hex) => Secret(from_hex(hex).and_then(|b| dpapi(&b, false)).and_then(|b| String::from_utf8(b).ok()).unwrap_or_default()),
            // Texto en claro (pegado a mano en el JSON): se acepta y se cifrará al guardar.
            None => Secret(raw),
        })
    }
}

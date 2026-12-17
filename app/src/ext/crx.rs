//! Paquetes CRX3 de la Chrome Web Store: cabecera protobuf, id de la extensión y firma RSA-SHA256 del desarrollador
//! (con BCrypt de Windows, sin dependencias nuevas). Formato: "Cr24" · versión 3 · tamaño de cabecera · cabecera
//! (`CrxFileHeader`) · ZIP. Lo firmado es "CRX3 SignedData\0" + tamaño + `signed_header_data` + ZIP.
use windows::Win32::Security::Cryptography::*;

pub const MAX_CRX: usize = 128 * 1024 * 1024;
const MAX_HEADER: usize = 1 << 20;

#[derive(Debug)]
pub struct Crx<'a> {
    pub rsa: Vec<Proof<'a>>,
    pub signed_header: &'a [u8],
    /// `crx_id` de la cabecera firmada (16 bytes).
    pub crx_id: Vec<u8>,
    pub archive: &'a [u8],
}

#[derive(Debug)]
pub struct Proof<'a> {
    pub public_key: &'a [u8],
    pub signature: &'a [u8],
}

fn varint(b: &[u8], i: &mut usize) -> Option<u64> {
    let mut v = 0u64;
    for shift in (0..64).step_by(7) {
        let byte = *b.get(*i)?;
        *i += 1;
        v |= ((byte & 0x7F) as u64) << shift;
        if byte & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}

/// Campos de un mensaje protobuf: (número, tipo, datos si es de longitud). Falla si está mal formado.
fn fields(b: &[u8]) -> Option<Vec<(u64, &[u8])>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let key = varint(b, &mut i)?;
        let (num, wt) = (key >> 3, key & 7);
        match wt {
            0 => {
                varint(b, &mut i)?;
            }
            1 => i = i.checked_add(8).filter(|&e| e <= b.len())?,
            5 => i = i.checked_add(4).filter(|&e| e <= b.len())?,
            2 => {
                let len = varint(b, &mut i)? as usize;
                let end = i.checked_add(len).filter(|&e| e <= b.len())?;
                out.push((num, &b[i..end]));
                i = end;
            }
            _ => return None,
        }
    }
    Some(out)
}

pub fn parse(b: &[u8]) -> Result<Crx<'_>, String> {
    if b.len() > MAX_CRX {
        return Err("el paquete es demasiado grande".into());
    }
    if b.len() < 12 || &b[0..4] != b"Cr24" {
        return Err("no es un paquete CRX".into());
    }
    let version = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
    if version != 3 {
        return Err(format!("CRX versión {version} (solo se admite CRX3)"));
    }
    let hlen = u32::from_le_bytes([b[8], b[9], b[10], b[11]]) as usize;
    if hlen > MAX_HEADER || 12 + hlen > b.len() {
        return Err("cabecera CRX fuera de rango".into());
    }
    let header = &b[12..12 + hlen];
    let archive = &b[12 + hlen..];
    let mut rsa = Vec::new();
    let mut signed_header: Option<&[u8]> = None;
    for (num, data) in fields(header).ok_or("cabecera CRX mal formada")? {
        match num {
            2 | 3 => {
                let f = fields(data).ok_or("prueba de firma mal formada")?;
                let key = f.iter().find(|(n, _)| *n == 1).map(|(_, d)| *d).ok_or("prueba sin clave")?;
                let sig = f.iter().find(|(n, _)| *n == 2).map(|(_, d)| *d).ok_or("prueba sin firma")?;
                // 3 = ECDSA: no se comprueba (no fija el id; la tienda firma con RSA).
                if num == 2 {
                    rsa.push(Proof { public_key: key, signature: sig });
                }
            }
            10000 => signed_header = Some(data),
            _ => {}
        }
    }
    let signed_header = signed_header.ok_or("falta la cabecera firmada")?;
    let crx_id = fields(signed_header).ok_or("cabecera firmada mal formada")?.into_iter().find(|(n, _)| *n == 1).map(|(_, d)| d.to_vec()).ok_or("falta crx_id")?;
    if crx_id.len() != 16 {
        return Err("crx_id no tiene 16 bytes".into());
    }
    Ok(Crx { rsa, signed_header, crx_id, archive })
}

pub fn sha256(data: &[&[u8]]) -> Option<[u8; 32]> {
    let mut out = [0u8; 32];
    let joined: Vec<u8>;
    let input: &[u8] = if data.len() == 1 {
        data[0]
    } else {
        joined = data.concat();
        &joined
    };
    let st = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, input, &mut out) };
    st.is_ok().then_some(out)
}

/// Id de extensión a partir de 16 bytes: cada medio byte 0–15 → 'a'–'p'.
pub fn id_from_bytes(b: &[u8]) -> String {
    b.iter().flat_map(|x| [x >> 4, x & 15]).map(|n| (b'a' + n) as char).collect()
}

/// Id que corresponde a una clave pública (SubjectPublicKeyInfo DER).
pub fn id_from_key(spki: &[u8]) -> Option<String> {
    Some(id_from_bytes(&sha256(&[spki])?[..16]))
}

pub fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|c| (b'a'..=b'p').contains(&c))
}

// ── DER mínimo (SubjectPublicKeyInfo RSA) ───────────────────────────────────────────────────────────────────────
fn der(b: &[u8], i: &mut usize, tag: u8) -> Option<std::ops::Range<usize>> {
    if *b.get(*i)? != tag {
        return None;
    }
    *i += 1;
    let first = *b.get(*i)? as usize;
    *i += 1;
    let len = if first < 0x80 {
        first
    } else {
        let n = first & 0x7F;
        if n == 0 || n > 4 {
            return None;
        }
        let mut l = 0usize;
        for _ in 0..n {
            l = (l << 8) | *b.get(*i)? as usize;
            *i += 1;
        }
        l
    };
    let start = *i;
    let end = start.checked_add(len).filter(|&e| e <= b.len())?;
    *i = end;
    Some(start..end)
}

const RSA_OID: [u8; 9] = [0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x01];

/// (módulo, exponente) de una clave RSA en SubjectPublicKeyInfo.
pub fn rsa_from_spki(spki: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let mut i = 0;
    let outer = der(spki, &mut i, 0x30)?;
    if outer.end != spki.len() {
        return None;
    }
    let mut j = outer.start;
    let alg = der(spki, &mut j, 0x30)?;
    let mut k = alg.start;
    let oid = der(spki, &mut k, 0x06)?;
    if spki[oid] != RSA_OID {
        return None;
    }
    let bits = der(spki, &mut j, 0x03)?;
    if spki.get(bits.start) != Some(&0) {
        return None;
    }
    let mut m = bits.start + 1;
    let seq = der(spki, &mut m, 0x30)?;
    let mut q = seq.start;
    let n = der(spki, &mut q, 0x02)?;
    let e = der(spki, &mut q, 0x02)?;
    let strip = |r: std::ops::Range<usize>| {
        let s = &spki[r];
        let z = s.iter().take_while(|&&c| c == 0).count();
        s[z..].to_vec()
    };
    let (n, e) = (strip(n), strip(e));
    (n.len() >= 128 && !e.is_empty() && e.len() <= 8).then_some((n, e))
}

/// Comprueba una firma RSA PKCS#1 v1.5 con SHA-256.
pub fn verify_rsa(spki: &[u8], message_hash: &[u8; 32], signature: &[u8]) -> bool {
    let Some((n, e)) = rsa_from_spki(spki) else { return false };
    let mut blob = Vec::with_capacity(24 + n.len() + e.len());
    blob.extend_from_slice(&BCRYPT_RSAPUBLIC_MAGIC.0.to_le_bytes());
    blob.extend_from_slice(&((n.len() * 8) as u32).to_le_bytes());
    blob.extend_from_slice(&(e.len() as u32).to_le_bytes());
    blob.extend_from_slice(&(n.len() as u32).to_le_bytes());
    blob.extend_from_slice(&0u32.to_le_bytes());
    blob.extend_from_slice(&0u32.to_le_bytes());
    blob.extend_from_slice(&e);
    blob.extend_from_slice(&n);
    unsafe {
        let mut key = BCRYPT_KEY_HANDLE::default();
        if BCryptImportKeyPair(BCRYPT_RSA_ALG_HANDLE, None, BCRYPT_RSAPUBLIC_BLOB, &mut key, &blob, 0).is_err() {
            return false;
        }
        let pad = BCRYPT_PKCS1_PADDING_INFO { pszAlgId: BCRYPT_SHA256_ALGORITHM };
        let ok = BCryptVerifySignature(key, Some(&pad as *const _ as *const _), message_hash, signature, BCRYPT_PAD_PKCS1).is_ok();
        let _ = BCryptDestroyKey(key);
        ok
    }
}

/// Lo que se firma en CRX3.
fn signed_digest(c: &Crx) -> Option<[u8; 32]> {
    let len = (c.signed_header.len() as u32).to_le_bytes();
    sha256(&[b"CRX3 SignedData\x00", &len, c.signed_header, c.archive])
}

/// Paquete comprobado: id que se esperaba, clave del desarrollador (para `manifest.key`) y ZIP.
pub struct Verified<'a> {
    pub id: String,
    pub public_key: &'a [u8],
    pub archive: &'a [u8],
}

/// Comprueba que el CRX es de la extensión `expected_id`: el `crx_id` firmado coincide, hay una clave RSA cuyo
/// SHA-256 da ese id y TODAS las firmas RSA son válidas. Las pruebas ECDSA (no habituales en la tienda) no se
/// comprueban: no aportan nada sobre el id.
pub fn verify<'a>(b: &'a [u8], expected_id: &str) -> Result<Verified<'a>, String> {
    let c = parse(b)?;
    let id = id_from_bytes(&c.crx_id);
    if id != expected_id {
        return Err(format!("el paquete es de otra extensión ({id})"));
    }
    let digest = signed_digest(&c).ok_or("no se pudo calcular el resumen")?;
    let mut dev: Option<&[u8]> = None;
    if c.rsa.is_empty() {
        return Err("el paquete no tiene firma RSA".into());
    }
    for p in &c.rsa {
        if !verify_rsa(p.public_key, &digest, p.signature) {
            return Err("firma no válida".into());
        }
        if id_from_key(p.public_key).as_deref() == Some(expected_id) {
            dev = Some(p.public_key);
        }
    }
    let public_key = dev.ok_or("ninguna firma corresponde al id de la extensión")?;
    Ok(Verified { id, public_key, archive: c.archive })
}

pub fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(data.len().div_ceil(3) * 4);
    for ch in data.chunks(3) {
        let n = (ch[0] as u32) << 16 | (*ch.get(1).unwrap_or(&0) as u32) << 8 | *ch.get(2).unwrap_or(&0) as u32;
        s.push(T[(n >> 18) as usize & 63] as char);
        s.push(T[(n >> 12) as usize & 63] as char);
        s.push(if ch.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        s.push(if ch.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    s
}

#[cfg(test)]
pub mod tests {
    use super::*;

    fn pb_bytes(num: u64, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut put = |mut v: u64| loop {
            let b = (v & 0x7F) as u8;
            v >>= 7;
            if v == 0 {
                out.push(b);
                break;
            }
            out.push(b | 0x80);
        };
        put(num << 3 | 2);
        put(data.len() as u64);
        out.extend_from_slice(data);
        out
    }

    fn der_tlv(tag: u8, body: &[u8]) -> Vec<u8> {
        let mut out = vec![tag];
        let l = body.len();
        if l < 0x80 {
            out.push(l as u8);
        } else if l < 0x100 {
            out.extend_from_slice(&[0x81, l as u8]);
        } else {
            out.extend_from_slice(&[0x82, (l >> 8) as u8, l as u8]);
        }
        out.extend_from_slice(body);
        out
    }

    /// Clave RSA de prueba (BCrypt): (clave, SPKI DER).
    pub struct TestKey(BCRYPT_KEY_HANDLE, pub Vec<u8>);

    impl TestKey {
        pub fn new() -> TestKey {
            unsafe {
                let mut key = BCRYPT_KEY_HANDLE::default();
                assert!(BCryptGenerateKeyPair(BCRYPT_RSA_ALG_HANDLE, &mut key, 2048, 0).is_ok());
                assert!(BCryptFinalizeKeyPair(key, 0).is_ok());
                let mut len = 0u32;
                let _ = BCryptExportKey(key, None, BCRYPT_RSAPUBLIC_BLOB, None, &mut len, 0);
                let mut blob = vec![0u8; len as usize];
                assert!(BCryptExportKey(key, None, BCRYPT_RSAPUBLIC_BLOB, Some(&mut blob), &mut len, 0).is_ok());
                let rd = |o: usize| u32::from_le_bytes([blob[o], blob[o + 1], blob[o + 2], blob[o + 3]]) as usize;
                let (ce, cn) = (rd(8), rd(12));
                let e = &blob[24..24 + ce];
                let n = &blob[24 + ce..24 + ce + cn];
                let int = |x: &[u8]| {
                    let mut v = x.to_vec();
                    if v[0] & 0x80 != 0 {
                        v.insert(0, 0);
                    }
                    der_tlv(0x02, &v)
                };
                let rsa = der_tlv(0x30, &[int(n), int(e)].concat());
                let mut bits = vec![0u8];
                bits.extend_from_slice(&rsa);
                let alg = der_tlv(0x30, &[der_tlv(0x06, &RSA_OID), vec![0x05, 0x00]].concat());
                let spki = der_tlv(0x30, &[alg, der_tlv(0x03, &bits)].concat());
                TestKey(key, spki)
            }
        }

        pub fn sign(&self, digest: &[u8; 32]) -> Vec<u8> {
            unsafe {
                let pad = BCRYPT_PKCS1_PADDING_INFO { pszAlgId: BCRYPT_SHA256_ALGORITHM };
                let mut len = 0u32;
                let _ = BCryptSignHash(self.0, Some(&pad as *const _ as *const _), digest, None, &mut len, BCRYPT_PAD_PKCS1);
                let mut sig = vec![0u8; len as usize];
                assert!(BCryptSignHash(self.0, Some(&pad as *const _ as *const _), digest, Some(&mut sig), &mut len, BCRYPT_PAD_PKCS1).is_ok());
                sig
            }
        }

        pub fn id(&self) -> String {
            id_from_key(&self.1).unwrap()
        }
    }

    /// CRX3 firmado con `keys` (la primera da el id salvo `id_override`).
    pub fn make_crx(keys: &[&TestKey], archive: &[u8], id_override: Option<&[u8]>, tamper_sig: bool) -> Vec<u8> {
        let first_id = &sha256(&[&keys[0].1]).unwrap()[..16];
        let signed = pb_bytes(1, id_override.unwrap_or(first_id));
        let len = (signed.len() as u32).to_le_bytes();
        let digest = sha256(&[b"CRX3 SignedData\x00", &len, &signed, archive]).unwrap();
        let mut header = Vec::new();
        for k in keys {
            let mut sig = k.sign(&digest);
            if tamper_sig {
                sig[10] ^= 1;
            }
            header.extend(pb_bytes(2, &[pb_bytes(1, &k.1), pb_bytes(2, &sig)].concat()));
        }
        header.extend(pb_bytes(10000, &signed));
        let mut out = b"Cr24".to_vec();
        out.extend_from_slice(&3u32.to_le_bytes());
        out.extend_from_slice(&(header.len() as u32).to_le_bytes());
        out.extend(header);
        out.extend_from_slice(archive);
        out
    }

    #[test]
    fn id_mapping() {
        assert_eq!(id_from_bytes(&[0x01, 0x23, 0xff]), "abcdpp");
        assert!(valid_id("cjpalhdlnbpafiamejdnhcphjbkeiagm"));
        assert!(!valid_id("cjpalhdlnbpafiamejdnhcphjbkeiagz"));
        assert!(!valid_id("../x"));
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"M"), "TQ==");
    }

    #[test]
    fn verifies_good_crx_and_rejects_bad() {
        let dev = TestKey::new();
        let publisher = TestKey::new();
        let zip = crate::ext::zip::tests::make_zip(&[("manifest.json", br#"{"name":"x","version":"1"}"#, true)]);
        let good = make_crx(&[&dev, &publisher], &zip, None, false);
        let v = verify(&good, &dev.id()).expect("válido");
        assert_eq!(v.public_key, &dev.1[..]);
        assert_eq!(v.archive, &zip[..]);
        // Otro id pedido.
        assert!(verify(&good, &publisher.id()).is_err());
        // Firma alterada.
        assert!(verify(&make_crx(&[&dev], &zip, None, true), &dev.id()).is_err());
        // ZIP alterado después de firmar.
        let mut bad = good.clone();
        let n = bad.len();
        bad[n - 3] ^= 1;
        assert!(verify(&bad, &dev.id()).is_err());
        // crx_id que no corresponde a ninguna clave (firmado, pero de otra extensión).
        let fake = [7u8; 16];
        let c = make_crx(&[&dev], &zip, Some(&fake), false);
        assert!(verify(&c, &id_from_bytes(&fake)).is_err());
        // Basura y versiones.
        assert!(parse(b"Cr24").is_err());
        let mut v2 = good.clone();
        v2[4] = 2;
        assert!(parse(&v2).is_err());
        let mut huge = good.clone();
        huge[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(parse(&huge).is_err());
    }
}

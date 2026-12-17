//! [`ApiKey`]: una clave de API que no se deja imprimir.
//!
//! No implementa `Display` ni `Serialize`; su `Debug` solo dice si está vacía. Al soltarla se
//! sobrescriben los bytes en memoria (lo mejor que se puede hacer con un `String`).

use std::fmt;

/// Clave de API de un proveedor.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct ApiKey(String);

impl ApiKey {
    pub fn new(key: impl Into<String>) -> Self {
        ApiKey(key.into().trim().to_string())
    }

    /// El texto de la clave. Úsalo solo para ponerlo en la cabecera de la petición.
    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl From<&str> for ApiKey {
    fn from(s: &str) -> Self {
        ApiKey::new(s)
    }
}

impl From<String> for ApiKey {
    fn from(s: String) -> Self {
        ApiKey::new(s)
    }
}

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.0.is_empty() { "ApiKey(vacía)" } else { "ApiKey(oculta)" })
    }
}

impl Drop for ApiKey {
    fn drop(&mut self) {
        // SAFETY: se escriben ceros (UTF-8 válido) sobre los bytes propios antes de liberarlos.
        unsafe { self.0.as_mut_vec().fill(0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_hides_key() {
        let k = ApiKey::new("  sk-test-FAKE-1234567890  ");
        assert_eq!(k.expose(), "sk-test-FAKE-1234567890");
        assert_eq!(format!("{k:?}"), "ApiKey(oculta)");
        assert_eq!(format!("{:?}", ApiKey::default()), "ApiKey(vacía)");
    }
}

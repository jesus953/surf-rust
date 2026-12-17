//! Fechas en UTC sin dependencias: los dos formatos que usa Surf en la IA.
//!
//! - [`utc_display`]: el `Display` de `chrono::DateTime<Utc>` del backend nativo
//!   (`2026-12-15 10:20:30.123456789 UTC`): `created_at` de los documentos de contexto y la fecha que
//!   se añade al final de los prompts del chat.
//! - [`iso8601`]: `new Date().toISOString()` del renderer (`2026-12-15T10:20:30.123Z`): `$DATE`.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Instante en UTC (segundos y nanosegundos desde 1970).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct UtcTime {
    pub secs: i64,
    pub nanos: u32,
}

impl UtcTime {
    pub fn now() -> Self {
        Self::from_system(SystemTime::now())
    }

    pub fn from_system(t: SystemTime) -> Self {
        match t.duration_since(UNIX_EPOCH) {
            Ok(d) => UtcTime { secs: d.as_secs() as i64, nanos: d.subsec_nanos() },
            Err(e) => {
                let d: Duration = e.duration();
                let mut secs = -(d.as_secs() as i64);
                let mut nanos = d.subsec_nanos();
                if nanos > 0 {
                    secs -= 1;
                    nanos = 1_000_000_000 - nanos;
                }
                UtcTime { secs, nanos }
            }
        }
    }

    pub fn from_unix(secs: i64, nanos: u32) -> Self {
        UtcTime { secs, nanos: nanos.min(999_999_999) }
    }

    /// (año, mes, día, hora, minuto, segundo).
    pub fn parts(&self) -> (i64, u32, u32, u32, u32, u32) {
        let days = self.secs.div_euclid(86_400);
        let rem = self.secs.rem_euclid(86_400) as u32;
        let (y, m, d) = civil_from_days(days);
        (y, m, d, rem / 3600, (rem % 3600) / 60, rem % 60)
    }
}

/// Algoritmo de Howard Hinnant: días desde 1970-01-01 → fecha civil.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// `2026-12-15 10:20:30.123456789 UTC` (fracción de 0, 3, 6 o 9 cifras, como `chrono`).
pub fn utc_display(t: UtcTime) -> String {
    let (y, mo, d, h, mi, s) = t.parts();
    let frac = if t.nanos == 0 {
        String::new()
    } else if t.nanos.is_multiple_of(1_000_000) {
        format!(".{:03}", t.nanos / 1_000_000)
    } else if t.nanos.is_multiple_of(1_000) {
        format!(".{:06}", t.nanos / 1_000)
    } else {
        format!(".{:09}", t.nanos)
    };
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}{frac} UTC")
}

/// `2026-12-15T10:20:30.123Z` (`Date.prototype.toISOString`).
pub fn iso8601(t: UtcTime) -> String {
    let (y, mo, d, h, mi, s) = t.parts();
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}.{:03}Z", t.nanos / 1_000_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        // 2026-12-15 10:20:30 UTC
        let t = UtcTime::from_unix(1_797_330_030, 123_456_789);
        assert_eq!(utc_display(t), "2026-12-15 10:20:30.123456789 UTC");
        assert_eq!(iso8601(t), "2026-12-15T10:20:30.123Z");
        assert_eq!(utc_display(UtcTime::from_unix(0, 0)), "1970-01-01 00:00:00 UTC");
        assert_eq!(utc_display(UtcTime::from_unix(951_782_400, 5_000_000)), "2000-02-29 00:00:00.005 UTC");
        assert_eq!(iso8601(UtcTime::from_unix(-1, 0)), "1969-12-31T23:59:59.000Z");
    }
}

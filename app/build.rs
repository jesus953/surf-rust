//! Recurso de Windows del ejecutable: icono (el que se ve en el Explorador, accesos directos y el instalador) y datos
//! de versión. El icono es el mismo que elige `glue::packaging::APP_ICON`: se lee de ahí para que solo haya una
//! constante que cambiar.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/glue/packaging.rs");
    println!("cargo:rerun-if-changed=assets/icon");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let src = std::fs::read_to_string("src/glue/packaging.rs").expect("src/glue/packaging.rs");
    let pick = |prefix: &str| -> String {
        let line = src.lines().find(|l| l.trim_start().starts_with(prefix)).unwrap_or_else(|| panic!("falta `{prefix}` en packaging.rs"));
        line.split(prefix).nth(1).unwrap_or_default().trim().trim_end_matches(';').trim().trim_matches('"').to_owned()
    };
    let icon = match pick("pub const APP_ICON: Icon = Icon::").as_str() {
        "Cactus" => "assets/icon/cactus.ico",
        "Girasol" => "assets/icon/girasol.ico",
        other => panic!("icono desconocido en APP_ICON: {other}"),
    };
    let surf_version = pick("pub const SURF_VERSION: &str =");
    let pkg = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    // 0.5.18 → 0x0000_0005_0012_0000 (mayor.menor.parche.0).
    let packed = |v: &str| -> u64 {
        let mut n = v.split('.').map(|p| p.parse::<u64>().unwrap_or(0)).chain(std::iter::repeat(0));
        let (a, b, c) = (n.next().unwrap_or(0), n.next().unwrap_or(0), n.next().unwrap_or(0));
        (a << 48) | (b << 32) | (c << 16)
    };
    let mut res = winresource::WindowsResource::new();
    res.set_icon(icon)
        .set("ProductName", "Surf Rust")
        .set("FileDescription", "Surf Rust")
        .set("InternalName", "surf-rs")
        .set("OriginalFilename", "surf-rs.exe")
        .set("ProductVersion", &pkg)
        .set("FileVersion", &format!("{pkg} (Surf alpha {surf_version})"))
        .set_version_info(winresource::VersionInfo::PRODUCTVERSION, packed(&pkg))
        .set_version_info(winresource::VersionInfo::FILEVERSION, packed(&pkg))
        .set_language(0x0c0a); // español (alfabetización internacional)
    if let Err(e) = res.compile() {
        // Sin el compilador de recursos (rc.exe del SDK de Windows) el programa funciona igual, solo sin icono en el
        // Explorador.
        println!("cargo:warning=sin recurso de Windows (icono y versión del .exe): {e}");
    }
}

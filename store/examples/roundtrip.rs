//! Lee un JSON de escritorios y lo vuelve a escribir en otro fichero (para comprobar que no cambia).
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let a = std::env::args().nth(1).ok_or("uso: roundtrip <entrada> <salida>")?;
    let b = std::env::args().nth(2).ok_or("uso: roundtrip <entrada> <salida>")?;
    let st = surf_store::load_desktops(std::path::Path::new(&a))?;
    surf_store::save_desktops(std::path::Path::new(&b), &st)?;
    Ok(())
}

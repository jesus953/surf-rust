//! Borra UNA nota por id, solo si está vacía y sin título (lo mismo que hace Surf al abandonarla).
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let s = surf_store::Store::open(std::path::Path::new(&a[1])).expect("abrir");
    println!("borrada: {:?}", s.delete_note_if_empty(&a[2]));
}

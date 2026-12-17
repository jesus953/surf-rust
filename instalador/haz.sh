#!/bin/bash
# Compila en release y genera instalador/salida/Surf-Rust-<versión>-setup.exe (Git Bash en Windows).
# Variables opcionales: MAKENSIS (ruta a makensis.exe 3.x), CARGO_TARGET_DIR (carpeta de compilación).
# Necesita Python con Pillow para la imagen lateral del instalador.
set -e
cd "$(dirname "$0")"; R=$(cygpath -w "$(cd .. && pwd)"); V=$(grep -m1 '^version' ../app/Cargo.toml | cut -d'"' -f2)
NS="${MAKENSIS:-$(cygpath -u "$LOCALAPPDATA")/electron-builder/Cache/nsis/nsis-3.0.4.1/Bin/makensis.exe}"
if [ -n "$CARGO_TARGET_DIR" ]; then T=$(cygpath -w "$CARGO_TARGET_DIR"); else T="$R\\app\\target\\instalador"; fi
CH=$(cygpath -w "${CARGO_HOME:-$HOME/.cargo}"); RH=$(cygpath -w "${RUSTUP_HOME:-$HOME/.rustup}")
# Rutas neutras dentro del ejecutable: el proyecto, la carpeta de compilación, el registro de cargo y la toolchain se
# ven como /src, /target, /cargo y /rustup; el .pdb se nombra sin carpeta.
export RUSTFLAGS="--remap-path-prefix=$R=/src --remap-path-prefix=$T=/target --remap-path-prefix=$CH=/cargo --remap-path-prefix=$RH=/rustup -C link-arg=/PDBALTPATH:%_PDB%"
(cd ../app && cargo build --release --target-dir "$T" 2>&1 | grep -E "^error|Finished")
mkdir -p salida
python - <<'PY'
from PIL import Image
i=Image.open('../icon/v3/cielo.png').convert('RGB'); f=Image.open('../icon/girasol-1024.png').convert('RGBA')
o=i.resize((314,314),1).crop((75,0,239,314)); f=f.resize((132,132),1); o.paste(f,(16,60),f); o.save('salida/lateral.bmp')
PY
MSYS2_ARG_CONV_EXCL='*' "$NS" -V2 -INPUTCHARSET UTF8 -DVERSION=$V "-DSALIDA=$R\\instalador\\salida\\Surf-Rust-$V-setup.exe" "-DEXE=$T\\release\\surf-rs.exe" "-DICONO=$R\\icon\\girasol.ico" "-DLATERAL=$R\\instalador\\salida\\lateral.bmp" "$R\\instalador\\surf-rust.nsi"
ls -la salida/*.exe; sha256sum salida/*.exe

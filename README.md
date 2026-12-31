# Surf Rust

[Español](#español) · [English](#english)

> **No oficial.** Surf Rust es un proyecto de la comunidad y **no tiene ninguna relación con Deta GmbH**, que no lo
> respalda ni le da soporte. / **Unofficial.** Surf Rust is a community project and is **not affiliated with
> Deta GmbH**, which neither endorses nor supports it.

<!-- CAPTURAS: pendiente de añadir capturas hechas con un perfil de prueba, sin datos personales. -->
<!-- SCREENSHOTS: to be added, taken with a test profile without personal data. -->

---

## Español

### Qué es

Surf Rust es una reescritura nativa, en Rust, del navegador **Surf alpha 0.5.18** (la versión Electron de Deta).
Reproduce su interfaz —barra lateral, escritorios, Mis cosas, notas, chat con IA, Visión— con una interfaz nativa
(egui + wgpu) y páginas web en Microsoft Edge WebView2. Usa el mismo formato de datos que Surf, así que puede abrir
una copia de tu perfil de Surf.

No es el Surf de código abierto de Deta (`deta/surf`, versiones 1.x): es una reimplementación independiente de la
alpha.

### Estado

**Alpha.** Se usa a diario, pero puede haber fallos y cambios en el formato de los datos. Haz copia de seguridad
de lo que te importe.

### Requisitos

- Windows 10 u 11 (64 bits).
- [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/) (viene con Windows 11
  y con las versiones recientes de Windows 10; el instalador avisa si falta).

La versión para Linux está pendiente.

### Instalación

1. Descarga `Surf-Rust-<versión>-setup.exe` de la sección **Releases** y comprueba su SHA-256 con el de
   `SHA256SUMS.txt`:
   ```powershell
   Get-FileHash .\Surf-Rust-0.1.10-setup.exe -Algorithm SHA256
   ```
2. Ejecútalo. Se instala solo para tu usuario (sin permisos de administrador) en
   `%LOCALAPPDATA%\Programs\Surf Rust`.

El instalador **no está firmado**, así que Windows SmartScreen puede mostrar «Windows protegió su PC». Si has
comprobado el SHA-256, pulsa **Más información → Ejecutar de todas formas**.

Los datos se guardan en `%APPDATA%\SurfRust`. Al desinstalar se pregunta si borrarlos (por defecto se conservan).

### Importar tu perfil de Surf

Si tienes Surf alpha instalado, la primera vez que abras Surf Rust te ofrecerá **copiar** tu perfil
(`%APPDATA%\Surf`): pestañas, escritorios, Mis cosas, notas, historial, ajustes, extensiones y sesiones. El perfil
original **solo se lee**: tu Surf sigue funcionando igual y puedes tener los dos a la vez. Puedes volver a importar
desde Ajustes.

También desde la línea de órdenes:

```powershell
surf-rs --import "$env:APPDATA\Surf" --dry-run    # ensayo: no escribe nada
```

### IA con tu propia clave

Las funciones de IA (chat, notas, Visión, resúmenes…) usan **tu propia clave de API** de OpenAI, Anthropic, Google
o de un servidor compatible con OpenAI, que pones en Ajustes → IA (o que se importa de tu perfil de Surf). Las
peticiones van directamente de tu equipo al proveedor que elijas; el proyecto no tiene servidores. La clave se
guarda cifrada con DPAPI de Windows en tu perfil.

### Privacidad

- **Sin telemetría**: Surf Rust no envía estadísticas ni datos de uso a nadie.
- El motor web arranca con SmartScreen, los experimentos de Edge y la red en segundo plano desactivados.
- Solo hay tráfico hacia las webs que visitas, el proveedor de IA que configures y las actualizaciones de
  componentes de WebView2 (certificados revocados, Widevine).

### Compilar desde el código

Necesitas Rust estable (MSVC) y, para el icono del `.exe`, el SDK de Windows (`rc.exe`; sin él compila igual).

```powershell
cd app
cargo build --release          # → target\release\surf-rs.exe
cargo test
```

Estructura:

| Carpeta | Qué hay |
|---|---|
| `app/` | El navegador (crate `surf`, binario `surf-rs.exe`). Todos los recursos van dentro del ejecutable. |
| `store/` | Capa de datos compatible con el perfil de Surf 0.5.18 (SQLite + recursos + JSON). |
| `ai/` | Capa de IA: chat en streaming (OpenAI, Anthropic, Google, compatibles), prompts, contexto, citas. |
| `editor/` | Fuente del editor de notas (tiptap 2). `npm install && npm run build` regenera `app/assets/editor/`. |
| `instalador/` | Script NSIS del instalador (`haz.sh`, necesita `makensis` y Python con Pillow). |
| `icon/` | Icono (girasol) y los scripts con los que se dibujó. |
| `tools/` | Utilidades de desarrollo (control de pruebas, mediciones). |

Algunos comentarios del código citan documentos internos de diseño (`spec/`, `reference/`, `ENTREGA.md`) que no
forman parte del repositorio. Algunas pruebas usan una copia de un perfil de Surf indicada con
`SURF_IMPORT_TEST_PROFILE` / `SURF_STORE_TEST_PROFILE`; sin ella se omiten.

### Licencia y créditos

Código bajo [Apache-2.0](LICENSE). Los recursos sacados de Surf alpha (iconos, imágenes, prompts, CSS) son de
Deta GmbH y se incluyen con permiso del creador de Surf; fuentes y bibliotecas de terceros mantienen su licencia.
Detalle en [NOTICE](NOTICE).

---

## English

### What it is

Surf Rust is a native rewrite, in Rust, of the **Surf alpha 0.5.18** browser (Deta's Electron version). It
reproduces its interface — sidebar, desktops, Stuff, notes, AI chat, Vision — with a native UI (egui + wgpu) and web
pages rendered by Microsoft Edge WebView2. It uses Surf's data format, so it can open a copy of your Surf profile.

It is not Deta's open-source Surf (`deta/surf`, 1.x releases): it is an independent reimplementation of the alpha.

### Status

**Alpha.** Usable day to day, but expect bugs and possible data-format changes. Back up anything you care about.

### Requirements

- Windows 10 or 11 (64-bit).
- [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/) (included in Windows 11
  and recent Windows 10; the installer warns you if it is missing).

A Linux version is pending.

### Installation

1. Download `Surf-Rust-<version>-setup.exe` from **Releases** and check its SHA-256 against `SHA256SUMS.txt`:
   ```powershell
   Get-FileHash .\Surf-Rust-0.1.10-setup.exe -Algorithm SHA256
   ```
2. Run it. It installs for your user only (no admin rights) into `%LOCALAPPDATA%\Programs\Surf Rust`.

The installer is **not code-signed**, so Windows SmartScreen may show "Windows protected your PC". If the SHA-256
matches, click **More info → Run anyway**.

Data lives in `%APPDATA%\SurfRust`. The uninstaller asks whether to delete it (kept by default).

### Importing your Surf profile

If Surf alpha is installed, on first launch Surf Rust offers to **copy** your profile (`%APPDATA%\Surf`): tabs,
desktops, Stuff, notes, history, settings, extensions and sessions. The original profile is **read only**: your Surf
keeps working and you can run both. You can import again from Settings.

From the command line:

```powershell
surf-rs --import "$env:APPDATA\Surf" --dry-run    # dry run: writes nothing
```

### AI with your own key

AI features (chat, notes, Vision, summaries…) use **your own API key** for OpenAI, Anthropic, Google or any
OpenAI-compatible server, entered in Settings → AI (or imported from your Surf profile). Requests go straight from
your computer to the provider you choose; the project runs no servers. The key is stored encrypted with Windows DPAPI
in your profile.

### Privacy

- **No telemetry**: Surf Rust sends no statistics or usage data anywhere.
- The web engine starts with SmartScreen, Edge experiments and background networking disabled.
- The only traffic is to the sites you visit, the AI provider you configure and WebView2 component updates (revoked
  certificates, Widevine).

### Building from source

You need stable Rust (MSVC) and, for the `.exe` icon, the Windows SDK (`rc.exe`; it builds without it too).

```powershell
cd app
cargo build --release          # → target\release\surf-rs.exe
cargo test
```

Layout: `app/` (the browser), `store/` (Surf-compatible data layer), `ai/` (AI layer), `editor/` (note editor source,
tiptap 2; `npm install && npm run build` regenerates `app/assets/editor/`), `instalador/` (NSIS installer), `icon/`,
`tools/` (dev utilities). Code comments and most docs are in Spanish. Some comments mention internal design documents
(`spec/`, `reference/`, `ENTREGA.md`) that are not part of the repository. A few tests need a copy of a Surf profile
(`SURF_IMPORT_TEST_PROFILE` / `SURF_STORE_TEST_PROFILE`) and are skipped without it.

### License and credits

Code under [Apache-2.0](LICENSE). Assets taken from Surf alpha (icons, images, prompts, CSS) belong to Deta GmbH and
are included with the permission of Surf's creator; third-party fonts and libraries keep their own licenses. Details
in [NOTICE](NOTICE).

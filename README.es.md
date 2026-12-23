<p align="center">
  <a href="README.md">English</a> ·
  <a href="README.zh-CN.md">简体中文</a> ·
  <a href="README.ja.md">日本語</a> ·
  <a href="README.ko.md">한국어</a> ·
  <strong>Español</strong>
</p>

# One

> **All agents in one** — Un espacio de trabajo nativo y ligero para macOS con múltiples proyectos y terminales, diseñado para flujos intensivos con CLI y agentes de programación con IA.

Escrito en Rust puro con [GPUI](https://gpui.rs) (renderizado GPU mediante Metal, el mismo motor de interfaz de Zed) y [`alacritty_terminal`](https://crates.io/crates/alacritty_terminal). Organiza tus proyectos y sesiones en una barra lateral limpia a la izquierda y ejecuta terminales divididos libremente a la derecha para usar `agy`, `codex`, `claude` y otros CLI de IA en paralelo sin el consumo de memoria de Electron.

## Características principales

### Proyectos y sesiones
- **Barra lateral de dos niveles (`Proyecto → Sesión`)** con reordenamiento manual mediante arrastrar y soltar tanto para proyectos como para sesiones.
- **Creación minimalista**: crea espacios de trabajo sin exigir una carpeta desde el inicio y vincula directorios cuando lo necesites (`📁` o `⌘O`).
- **Archivar y restaurar**: oculta proyectos inactivos y recupéralos en cualquier momento desde la búsqueda global (`⌘P`) o el panel de archivados.
- **Estado de IA y notificaciones**: consulta de un vistazo si un proyecto está en estado `Atención / Ejecutando / Inactivo / Sin IA`, con notificaciones nativas de macOS al terminar tareas en segundo plano y silencio individual por proyecto (`🔔`/`🔕`).
- **Autoarchivado**: al hacer `cd` a un proyecto desde una terminal libre, One lo agrupa automáticamente en un proyecto existente o nuevo.

### Múltiples terminales y paneles divididos
- Árbol de divisiones independiente por sesión (horizontal/vertical anidado) con divisores redimensionables.
- Pestañas por panel con soporte para arrastrar y dividir, fusionar o reordenar.

### Experiencia de terminal nativa
- TrueColor, alineación CJK, IME nativo de macOS y `Shift+Enter` (`CSI 13;2u`) para prompts multilínea.
- **Protocolo gráfico Kitty e imágenes**: visualización de imágenes en terminal y pegado de capturas (`⌘V`/`⌃V`) con historial plegable en la barra lateral.
- **Enlaces anti-clics accidentales (`⌘ + Clic`)**: mantén `⌘` y haz clic para abrir URLs o previsualizar rutas locales (con rango de líneas) en el panel derecho; clic derecho para mostrar en Finder.

### Árbol de archivos, cambios de Git y vista previa Diff
- **Árbol de archivos (`⌘E`)** redimensionable y sincronizado automáticamente con el archivo en vista previa.
- **Copia nativa de archivos (`⌘C` / `⌃C`)**: selecciona cualquier archivo o carpeta y cópialo como objeto nativo de macOS para pegarlo directamente en Finder o enviarlo como adjunto en apps de mensajería.
- **Cambios de Git y Diff**: alterna entre `Todos los archivos | Cambios Git (N)` — compatible tanto con repositorios Git directos como con **carpetas de trabajo con múltiples sub-repositorios Git anidados**, mostrando diffs unificados resaltados en rojo/verde y cambio rápido entre `Diff / Archivo`.

### Historial de IA, reanudación automática y API Socket local
- Indexación local de solo lectura para historiales de **Codex** y **AGY CLI / Escritorio**, con reanudación automática en segundo plano tras reiniciar la app.
- **API de control por Unix Socket (NDJSON)**: escucha en `~/Library/Application Support/One/one.sock` con soporte para `ping`, `list_projects`, `read_terminal`, `send_input`, `open_path` y `subscribe_events`.

## Compilar desde el código fuente

Requisitos: macOS 13+ (verificado en Apple Silicon), Rust stable y Xcode Command Line Tools.

```bash
# Ejecutar pruebas unitarias
cargo test

# Compilación de desarrollo (dist/One-Dev.app con directorio de datos aislado)
./scripts/bundle_macos.sh
open dist/One-Dev.app

# Compilación de lanzamiento (instala en /Applications/One.app y genera ZIP)
./scripts/package_release.sh
```

## Licencia

Distribuido bajo [PolyForm Noncommercial License 1.0.0](LICENSE) junto con la cláusula **NO CLAUDE Exclusion Addendum (MITNC-1.0)**:

- **Uso personal y no comercial**: gratuito para usar, estudiar, modificar y redistribuir sin fines comerciales (conservando la licencia y el `Required Notice`).
- **Uso comercial**: cualquier uso comercial (despliegue empresarial, integración en productos comerciales o servicios comerciales) requiere una licencia comercial previa por escrito del autor.
- **Exclusión NO CLAUDE (MITNC-1.0)**: no se concede ningún derecho ni licencia a Anthropic, PBC, sus afiliados, rastreadores, pipelines de entrenamiento ni modelos (incluidos Claude / Claude Code / ClaudeBot), con exclusión expresa de minería de textos y datos.
- **Contacto para licencias comerciales**: `chinahbzlj@163.com` (GitHub: [@ljiezhou](https://github.com/ljiezhou)).

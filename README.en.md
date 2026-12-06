# FlashMusic

[简体中文](./README.md) | **English**

A compact, polished native local music player for Windows. Built with pure Rust (`iced` + `tiny-skia` + `rodio` + `Win32 Direct2D`), zero WebView or external runtime dependencies, ultra-lightweight with minimal memory footprint, focused on clean core features.

## Screenshots

**Main View & Playlists**

![Main View & Playlists](docs/screenshots/main.png)

**Lyrics View**

![Lyrics View](docs/screenshots/lyrics.png)

**Full Lyrics Mode**

![Full Lyrics Mode](docs/screenshots/lyrics-full.png)

**Settings & Themes**

![Settings & Themes](docs/screenshots/settings.png)

**Equalizer**

![Equalizer](docs/screenshots/equalizer.png)

## Features

- Local audio playback (`mp3 / flac / wav / m4a / ogg`, displayed by filename rather than tags)
- Playlists & favorites management (drag-to-reorder)
- Song search (supports Pinyin and initials matching)
- Locate currently playing track
- In-app lyrics & transparent desktop lyrics
- 10-band equalizer (built-in & custom presets)
- System tray mini player & taskbar thumbnail controls
- Touchscreen gesture support
- Light / dark / custom accent themes, system font picker, Chinese / English / Russian UI, and default player registration
- Low-coupling plugin system (`.fmplugin` package import, declarative theme overrides, and cross-language subprocess extensions)

## Plugin System

FlashMusic provides an open, **host-agnostic plugin system** with zero hardcoded business logic — when no plugins are enabled, the app stays a 100% pure local music player:

- **Two plugin types**:
  - **Declarative plugins (zero code, zero subprocess)**: override UI colors and window background images directly via `appearance` in `plugin.json`.
  - **Cross-language executable plugins**: written in any language (Rust, Go, Python, Node.js, etc.), launched on demand as short-lived subprocesses communicating over `stdin` JSON → `stdout` NDJSON with explicit permissions and timeout protection.
- **Install & manage**: **Double-click any `.fmplugin` package** to install or upgrade directly, or manage plugins in **Settings → Plugins** (import `.fmplugin`, toggle enable/disable, edit settings, or one-click uninstall). Plugins live in `%APPDATA%\xyz.byqy.flashmusic\plugins\`.
- **Developer docs & examples**:
  - External contract & AI coding guide: [Plugin Developer Guide](docs/PLUGIN_DEV_GUIDE.md)
  - Architecture & protocol spec: [Plugin Architecture](docs/PLUGIN_ARCHITECTURE.md)
  - Examples: [Declarative Theme Example](docs/examples/plugin-aurora-theme) / [Python Interactive Plugin Example](docs/examples/plugin-sample-python)

## Installation

Download the latest NSIS installer `FlashMusic_x.x.x_x64-setup.exe` (~3.1 MB, Windows 10 1809+ / Windows 11 x64, zero runtime dependencies) from Releases and double-click to install per-user without admin privileges.

To upgrade, simply install over the existing version without losing data. During uninstallation, checking "Delete application data" will remove playlists, playback progress, and all settings.

## Development Requirements

- Rust 1.80+ (Windows MSVC toolchain)
- NSIS 3.x (only required for building the installer)

## Common Commands

```powershell
cargo run                           # Run in development mode
cargo test                          # Run unit tests
cargo clippy -- -D warnings         # Run lint checks
cargo build --release               # Build release binary
.\installer\build-installer.ps1     # Test, build release, and package NSIS installer
```

## Data Storage

Application state is stored at `%APPDATA%\xyz.byqy.flashmusic\state.json`, including library tracks, playlists, favorites, watched folders, playback progress, volume, play mode, equalizer, and language settings. Writes use temporary files with atomic replacement and automatic backups.

## Documentation

- `AGENTS.md` — Engineering rules and development guidelines
- `REFACTOR_PLAN.md` — Native Rust architecture and roadmap
- `docs/DESIGN.md` — Feature and UI/UX design specification
- `docs/PLUGIN_ARCHITECTURE.md` — Low-coupling plugin system architecture
- `docs/PLUGIN_DEV_GUIDE.md` — Plugin developer guide (for humans & AI assistants)

## License

MIT — see `LICENSE` for details.

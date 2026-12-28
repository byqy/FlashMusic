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

- Local audio playback (`mp3 / flac / wav / m4a / ogg` with Windows Media Foundation fallback decoding, displayed by filename rather than tags; double-clicking external files plays without adding them to All Songs)
- Playlists & favorites management (drag-to-reorder playlists and tracks; playlists can import standalone local audio files isolated from All Songs)
- Multi-track "Play Next" queue (LIFO order with a popover queue manager in the bottom control bar)
- Song search (supports Pinyin and initials matching, with seamless integration for online search plugins)
- Locate currently playing track with smart follow-playback auto-scroll
- In-app lyrics & transparent desktop lyrics
- 10-band equalizer (built-in & custom presets)
- In-app & system-wide global hotkeys, Windows media keys / SMTC integration, and customizable shortcuts in Settings
- System tray (hover to show mini player, left-click to open main window) & taskbar thumbnail controls
- Touchscreen gestures and edge/corner window resizing
- Built-in Appearance Studio (8 built-in presets, detached live-preview window, per-mode dark/light colors with shared background, solid / auto-compressed local image / synced blurred desktop wallpaper, JSON import/export), system font picker, UI font scaling, Chinese / English / Russian UI, default player registration, and in-app auto-updates
- Low-coupling plugin system (official preset plugin catalog with one-click install/update, `.fmplugin` import, and cross-language subprocess extensions)

## Plugin System

FlashMusic provides an open, **host-agnostic plugin system** with zero hardcoded business logic — when no plugins are enabled, the app stays a 100% pure local music player:

- **Cross-language executable plugins**: written in any language (Rust, Go, Python, Node.js, etc.; `plugin.json` must specify a non-empty `command`), launched on demand as short-lived subprocesses communicating over `stdin` JSON → `stdout` NDJSON with explicit permissions and timeout protection. When an online search plugin is enabled, the main search bar seamlessly integrates online search, in-app preview, and cache-to-library playback.
- **Install & manage**: Install or check updates with one click from the official preset catalog in **Settings → Plugins** (includes `fmp-lrc`), **double-click any `.fmplugin` package** to install or upgrade directly, or manually import `.fmplugin`, toggle enable/disable, edit settings, and uninstall. Plugins live in `%APPDATA%\xyz.byqy.flashmusic\plugins\`.
- **Developer docs & examples**:
  - External contract & AI coding guide: [Plugin Developer Guide](docs/PLUGIN_DEV_GUIDE.md)
  - Architecture & protocol spec: [Plugin Architecture](docs/PLUGIN_ARCHITECTURE.md)
  - Example: [Python Interactive Plugin Example](docs/examples/plugin-sample-python)

## Installation

Download the latest NSIS installer `FlashMusic_x.x.x_x64-setup.exe` (~2.4 MB, Windows 10 1809+ / Windows 11 x64, zero runtime dependencies) from Releases and double-click to install per-user without admin privileges.

FlashMusic includes automatic update checks and one-click in-app upgrades. To upgrade manually, install over the existing version without losing data. During uninstallation, checking "Delete application data" will remove all data and cache under `%APPDATA%\xyz.byqy.flashmusic\` and `%LOCALAPPDATA%\xyz.byqy.flashmusic\`.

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

Application state is stored at `%APPDATA%\xyz.byqy.flashmusic\state.json`, including library tracks, playlists, favorites, watched folders, playback progress, volume, play mode, equalizer, language, shortcuts, custom appearance profiles, UI font scaling, window size/maximized state, and plugin settings. Compressed background images copied on save are stored under `%APPDATA%\xyz.byqy.flashmusic\`, and online preview/cache files are stored under `%LOCALAPPDATA%\xyz.byqy.flashmusic\`. Writes use temporary files with atomic replacement and automatic backups.

## Documentation

- `CHANGELOG.md` — Release changelog
- `AGENTS.md` — Engineering rules and development guidelines
- `REFACTOR_PLAN.md` — Native Rust architecture and roadmap
- `docs/DESIGN.md` — Feature and UI/UX design specification
- `docs/PLUGIN_ARCHITECTURE.md` — Low-coupling plugin system architecture
- `docs/PLUGIN_DEV_GUIDE.md` — Plugin developer guide (for humans & AI assistants)

## License

MIT — see `LICENSE` for details.

# WinSearchX

简体中文 | [English](README_EN.md)

[![LINUX DO](https://img.shields.io/badge/Community-LINUX%20DO-1f6feb?style=flat-square)](https://linux.do)

**WinSearchX** is a **pure-native Rust** Windows 11 desktop search replacement built with **Win32 + Software Direct2D + `UpdateLayeredWindow` + Built-in NTFS MFT/USN** — **zero D3D11/GPU driver stack, zero WebView2, zero .NET runtime, zero `explorer.exe` DLL injection**.

## Why WinSearchX?

In enterprise DLP / transparent-encryption environments, Windows 11's built-in search (`SearchHost.exe`) relies heavily on WebView2 / Edge components and can easily freeze or render blank. WinSearchX replaces it with a sub-megabyte pure-native Rust binary that drops heavy GPU driver stacks, keeps idle CPU at 0%, and is immune to WebView2/script issues.

## Screenshots

| Compact Floating Popup (Win+S / Taskbar) | Start Panel & Pinyin Highlight |
| :---: | :---: |
| ![Compact floating popup](docs/screenshots/01_compact_menu.png) | ![Start panel with Pinyin search](docs/screenshots/02_start_pinyin_search.png) |
| **Live Calculator & Base Conversion** | **Settings & 8 Glass Skins** |
| ![Live calculator preview](docs/screenshots/03_start_calc_preview.png) | ![Settings and glass skins](docs/screenshots/04_settings_skins.png) |

## Key Features (v0.6.0 Ultra-Light Rendering + Built-in NTFS Search)

- **Zero D3D11 / Ultra-Low Memory**: Uses software `ID2D1DCRenderTarget` + 32bpp premultiplied `DIBSection` + `UpdateLayeredWindow` with lazy surface creation and automatic buffer release when hidden — completely avoids loading `d3d11.dll` / `dxgi.dll` / GPU driver compilers.
- **Built-in Native NTFS MFT / USN Journal Engine**: Compact byte-arena + FRN parent-chain path reconstruction with real-time `FSCTL_READ_USN_JOURNAL` sync to replace Everything with zero external dependencies when elevated. Non-elevated mode gracefully falls back to Everything IPC → directory index, with a one-click standard UAC restart option in Settings.
- **Win11 26H2 Dual-Mode Minimal UI** (default `Win11Adaptive`, switchable to `ClassicLaunchpad` in Settings):
  - **Compact Floating Popup (`Win+S` / `Alt+S` / Taskbar Search)**: `432×510` DIP rounded card with a bottom search box, recent apps with relative timestamps, and a quick mute toggle row.
  - **Spacious Start Menu Panel**: Top pill search bar with a clean "Recent" view; typing expands category tabs and the right rich-media preview pane.
- **Inline Hover Actions & Custom Fluent Context Menu**: Hovering or selecting a row reveals inline `...` and `↗` buttons. The custom layered Fluent popup menu adapts to all 8 light/dark skins, overflows the compact popup cleanly, and provides Run as administrator, Pin to Start/Taskbar, Open file location, App settings, Uninstall, Remove from list (persisted with instant refresh), and Copy/Properties actions.
- **Chinese IME Polish**: Accent-underlined inline composition and precise candidate positioning prevent double-commit glitches and legacy white composition boxes.
- **8 Light/Dark Glass Skins & Real Per-Pixel Transparency** (`15%–100%` opacity slider).
- **Zero-Injection System Integration** (`Win+S`, Start Menu search box, and taskbar search icon).
- **Real-Time App Indexing, Tiered Ranking, Pinyin Initials, Calculator/Color & Rich Previews**.
- **Backward-Compatible Config**: Reuses `%APPDATA%\WinSearchX\config.json` seamlessly.

## Build from Source

Requires Rust (`stable-x86_64-pc-windows-msvc` or `stable-x86_64-pc-windows-gnu`):

```powershell
cargo test
cargo build --release
```

The output binary is at `target\release\WinSearchX.exe`.

## Community

Discussion, feedback, and ideas are welcome on **[LINUX DO](https://linux.do)** — thanks to the community for supporting open-source developers.

## License

[MIT + No Capture License (MITNC-1.1)](LICENSE)

> Built on permissive MIT-style terms while excluding parties engaged in asymmetric AI research restrictions or VIP gating. This is a source-available license (not OSI-approved Open Source).

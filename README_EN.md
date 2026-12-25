# WinSearchX

简体中文 | [English](README_EN.md)

**WinSearchX** is a **pure-native Rust** Windows 11 desktop search replacement built with **Win32 + Direct2D + DirectWrite + DirectComposition** — **zero WebView2, zero .NET runtime, zero `explorer.exe` DLL injection**.

## Why WinSearchX?

In enterprise DLP / transparent-encryption environments, Windows 11's built-in search (`SearchHost.exe`) relies heavily on WebView2 / Edge components and can easily freeze or render blank. WinSearchX replaces it with a pure-native Rust binary that starts fast, uses minimal memory, and is immune to WebView2/script issues.

## Key Features (v0.5.0 Pure Native Rust)

- **Ultra-lightweight**: Single standalone `WinSearchX.exe` with no external runtime and near-**0%** idle CPU when hidden.
- **Win11 26H2 Dual-Mode Minimal UI** (default `Win11Adaptive`, switchable to `ClassicLaunchpad` in Settings):
  - **Compact Floating Popup (`Win+S` / `Alt+S` / Taskbar Search)**: `432×510` DIP rounded card with a bottom search box, recent apps with relative timestamps, and a quick mute toggle row.
  - **Spacious Start Menu Panel**: Top pill search bar with a clean "Recent" view; typing expands category tabs and the right rich-media preview pane.
- **8 Light/Dark Glass Skins & Real Per-Pixel Transparency**: Acrylic, Mica, Liquid Glass, Aurora Glass, Frosted White, Light Mica, Pure Transparent, and Solid Dark, with a `15%–100%` opacity slider powered by DirectComposition.
- **Zero-Injection System Integration**: Takes over `Win+S`, Start Menu search box, and taskbar search clicks via low-level hooks and `SetWinEventHook` + UIA without injecting into `explorer.exe`.
- **Real-Time App Indexing & Tiered Ranking**: Scans Start Menu, Desktop executable `.lnk` shortcuts, and `shell:AppsFolder` UWP apps with `ReadDirectoryChangesW` auto-watch; Applications strictly outrank Files on the "All" tab while absolute local paths jump straight to Tier 0.
- **Everything IPC + Fallback Index**: Connects to Everything via `WM_COPYDATA` IPC with a multi-directory fallback scanner.
- **Pinyin Initials & Highlighting**, **Calculator & Color Preview**, and **Rich Image/Code Previews**.
- **Backward-Compatible Config**: Reuses `%APPDATA%\WinSearchX\config.json` seamlessly.

## Build from Source

Requires Rust (`stable-x86_64-pc-windows-msvc` or `stable-x86_64-pc-windows-gnu`):

```powershell
cargo test
cargo build --release
```

The output binary is at `target\release\WinSearchX.exe`.

## License

[MIT License](LICENSE)

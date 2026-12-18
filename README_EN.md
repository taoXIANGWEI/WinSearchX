[简体中文](./README.md) | English

# WinSearchX

A lightweight, pure native, **zero-WebView2 Windows 11 search replacement** licensed under MIT.

## Download & Install

Grab the latest binaries from **[GitHub Releases](https://github.com/taoXIANGWEI/WinSearchX/releases/latest)**:
- **`WinSearchX-v*-win-x64-Setup.exe` (Recommended · Standard Installer)**: Modern Windows setup wizard supporting per-user (non-admin) installation, desktop shortcut, and launch-at-startup option.
- **`WinSearchX-v*-win-x64-Portable.zip` (Portable Single-File Edition)**: Self-contained with .NET 6 runtime bundled—just extract and run `WinSearchX.exe` without installing any runtime.

## Why WinSearchX?

The built-in Windows 11 search host (`SearchHost.exe`) relies heavily on Microsoft Edge WebView2 running inside an AppContainer sandbox along with Crashpad pipes. On certain Windows 11 builds (such as 26H2 Build 26300) or in enterprise environments with Data Loss Prevention (DLP) / encryption drivers injecting user-mode hooks, the WebView2 sandbox child processes can deadlock—leaving users with a **blank search popup, an endlessly spinning top progress bar, and an unresponsive input box**.

Meanwhile, forcefully overwriting `SearchHost.exe` inside `MicrosoftWindows.Client.CBS` is unsafe: it is protected by `TrustedInstaller` and Appx signature validation, shares runtime components with IME candidate windows and Snipping components, gets reverted by Windows Updates, and easily triggers endpoint security alerts.

**WinSearchX** was built to solve this cleanly using **pure `.NET 6 + WPF + Win32 APIs**:
- **Zero WebView2**: Never launches `msedgewebview2.exe`, avoiding AppContainer Crashpad stalls and blank screens forever.
- **Zero External NuGet Packages**: Compiles out-of-the-box with zero third-party supply-chain dependencies.
- **Zero System Modification / Zero DLL Injection**: Never injects into `explorer.exe` or patches protected system binaries—instead using safe low-level hooks and native IPC for seamless integration.

---

## Key Features

### 1. Seamless Native Windows 11 Search Takeover
- **Intercepts Start Menu Search Box Only (Never Breaks the Start Button)**: Pressing `Win` or clicking the Windows Start icon opens the normal Start Menu as usual. Clicking the top search bar (`SearchBoxToggleButton`) intercepts the click before `SearchHost.exe` opens, dismisses the Start Menu cleanly, and brings **WinSearchX** into foreground focus.
- **One-Click Return to Start Menu**: When opened from the Start Menu, a highlighted **`←`** button appears at the left of the search bar—click it or press **`Alt + ←`** to smoothly dismiss **WinSearchX** and reopen the Windows Start Menu.
- **Taskbar Search Icon / Box Takeover**: Optionally intercepts clicks on the native Windows 11 taskbar search icon/box on both primary and secondary monitors (with full-screen window guard to prevent accidental triggers).
- **Keyboard & Single-Instance Launch**: Intercepts `Win + S` via a low-level keyboard hook (preserving `Win + Shift + S` screenshots), supports a configurable fallback global hotkey (`Alt + S` by default), and toggles cleanly when pinned to the taskbar.
- **Adaptive Size & Per-Monitor V2 DPI Alignment**: Automatically reads the system taskbar alignment (`TaskbarAl`) and Start Menu coordinates to match its width, height, and position seamlessly across mixed-DPI multi-monitor setups.

### 2. Eight Light & Dark Fluent 2 Skins & Live Opacity Control
- Includes **8 curated Light & Dark presets**: **Acrylic**, **Mica**, **Liquid Glass**, **Aurora Glass**, **Frosted White (Light)**, **Light Mica (Light)**, **Pure Transparent**, and **Solid Dark**—cycle instantly via the palette button with automatic semantic text/icon/menu contrast adaptation.
- **Real-Time Opacity Slider (`15% ~ 100%`)**: True per-pixel alpha transparency lets you see desktop/windows behind **WinSearchX** even when Windows system transparency is disabled (and automatically layers live blur when enabled).
- **Two-Column Settings Navigation**: Win11 left-rail navigation (*Appearance / Entry & Hotkeys / Search & Engine / About*), built-in colorful mini live preview card, and a **"Preview Main Window"** toggle that syncs changes in real time and reverts cleanly on Cancel.

### 3. Home Launchpad, Rich-Media Preview & Fluent 2 Motion
- **Home Launchpad**: Empty queries display a **5-column Quick Launch app icon grid**, clickable **Recent Search chips** (with clear-all), and **3-column quick system tools**—typing any character, switching tabs, or pressing `↓` cross-fades smoothly into the dual-pane results view.
- **Sliding Tab Pill & Semantic Highlighting**: Animated mercury sliding pill behind category tabs, grouped category headers (*Best Match / Apps / Files / Settings...*), multi-token & **Pinyin-initials title highlighting**, and tactile `<kbd>` keycap hints in the footer.
- **Rich-Media Right Preview Pane**: Async rounded thumbnails with pixel dimensions for image files; safe 12-line monospace snippets for text/code files (binary `\0` guarded); bold hero calculation cards with HEX/BIN badges; and live `#HEX` / `rgb()` color swatch previews with RGB & HSL values.
- **Spring Physics & Inertial Scrolling**: Layered entrance/exit animations, cursor-tracking Reveal Spotlight (`PointerGlow`), gradient hover sweep, and on-demand pixel-smooth wheel scrolling with elastic boundary bounce.

### 4. Fast All-in-One Local & Full-Disk Search (with Pinyin Initials Support)
- **Installed Apps (Auto-Watched & App-First Ranking)**: Continuously watches Start Menu, Desktop executable `.lnk` shortcuts, and Store `Packages` directories with 1.2s debounced auto-refresh so newly installed apps appear immediately without manual re-indexing; resolves KnownFolder GUID paths (`cleanmgr.exe`, `printmanagement.msc`, `psr.exe`), reads localized shell display names, extracts high-res icons via `IShellItemImageFactory`, launches UWP / Store / `Microsoft.AutoGenerated.*` entries through `shell:AppsFolder\<AUMID>`, and filters dead shortcuts; tiered ranking in the **All** tab prioritizes Applications over Files.
- **Full-Disk File Search via Everything IPC**: Pure C# `WM_COPYDATA` client with a Win32 message pump for **Everything** (1.4 & 1.5a), supporting native Everything query syntax, single Chinese character queries, smart relevance ranking (up to 80 results in the File tab), total-hit counts with **"View all in Everything"**, and automatic multi-threaded local user-folder fallback when Everything is not running.
- **Windows Settings & Tools**: Instant access to 36+ `ms-settings:*` pages and admin tools (`taskmgr`, `services`, `devmgmt`, etc.) with English, Chinese, and Pinyin initials matching.
- **Built-in Calculator**: Safe recursive-descent math evaluator supporting arithmetic, powers, parentheses, `sqrt/sin/cos/log/ln/pi/e`, and `0x` hex literals with one-key copy.
- **System Commands & Web Search**: Lock, sleep, empty Recycle Bin, restart Explorer, refresh index, confirmed shutdown/restart, plus `bd `, `bing `, `g `, and `gh ` web search prefixes.
- **Rich Context Menus**: Tailored Fluent dark right-click menus (`Shift + F10` / `Menu` key supported) for local apps, UWP apps, files/folders, settings, calculations, commands, and web queries.

---

## Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Win + S` / `Alt + S` | Toggle **WinSearchX** search panel |
| `Alt + ←` | Smoothly close and return to / open Windows 11 Start Menu |
| `↑` / `↓` | Move selection up / down |
| `Enter` | Launch selected item / copy calculation result |
| `Ctrl + Enter` | Run primary secondary action (e.g., Run as Admin / Reveal in Explorer) |
| `Shift + F10` / `Menu` / Right Click | Open rich Fluent context menu for the selected item |
| `Tab` | Cycle category filter tabs (All / Apps / Files / Settings / Commands) |
| `Esc` | Dismiss **WinSearchX** or close Settings |

---

## Build & Self-Test from Source

Prerequisites: `.NET 6 SDK` (Windows x64).

```powershell
# Build Release (0 warnings, 0 errors)
dotnet build WinSearchX.sln -c Release

# Run automated core self-tests (50 assertions)
dotnet run --project tests/WinSearchX.SelfTest/WinSearchX.SelfTest.csproj -c Release

# Launch WinSearchX
.\src\WinSearchX\bin\Release\net6.0-windows\WinSearchX.exe
```

---

## Project Structure

```text
WinSearchX/
├─ LICENSE                                 # MIT License
├─ README.md                               # Chinese README
├─ README_EN.md                            # English README
├─ WinSearchX.sln                          # Visual Studio / .NET solution
├─ src/WinSearchX/
│  ├─ app.manifest                         # Per-Monitor V2 DPI awareness manifest
│  ├─ Assets/app.ico                       # Win11-style multi-size search icon
│  ├─ Models/                              # SearchResult & AppConfig models
│  ├─ Native/                              # DWM backdrop/blur, LL hooks, Shell helpers, Everything IPC
│  ├─ Providers/                           # App, File, Settings, Calculator & Color, Command & Web providers
│  ├─ Services/                            # Pinyin helper, IconService, Light/Dark SkinService, RichPreviewService & Engine
│  └─ UI/                                  # MainWindow, SettingsWindow & HighlightHelper (Fluent 2 motion & skins)
└─ tests/WinSearchX.SelfTest/              # Automated regression test suite (50 assertions)
```

Contributions, issues, and PRs for new `ISearchProvider` plugins or skins are warmly welcome!

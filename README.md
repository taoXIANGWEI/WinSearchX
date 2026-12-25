# WinSearchX

[English](README_EN.md) | 简体中文

**WinSearchX** 是一款专为 Windows 11 打造的**纯原生 Rust** 桌面搜索引擎替代工具（**Win32 + Direct2D + DirectWrite + DirectComposition**），**零 WebView2、零 .NET 运行时、零 `explorer.exe` DLL 注入**。

## 为什么开发 WinSearchX？

在部分企业终端安全/透明加密（DLP）环境中，Windows 11 内置搜索（`SearchHost.exe`）因依赖 WebView2 / Edge 进程与脚本组件，极易出现搜索面板空白、卡死或持续转圈。WinSearchX 使用纯原生 Rust + Direct2D 从零构建，彻底绕开浏览器内核，做到**毫秒级冷启动、极低内存占用与 100% 免疫脚本/WebView2 故障**。

## 核心特性（v0.5.0 纯原生 Rust 重构版）

- **极致轻量**：单文件 `WinSearchX.exe`（无外部运行时依赖），隐藏态 CPU 接近 **0%**。
- **Win11 26H2 双形态极简设计**（默认 `Win11Adaptive`，可在设置中切回经典启动台）：
  - **紧凑极简浮窗（`Win+S` / `Alt+S` / 任务栏搜索）**：`432×510` DIP 圆角浮窗，底部柔和聚焦搜索框（无多余通栏蓝线），上方展示最近应用与相对时间 + 系统快捷操作（静音/取消静音）。
  - **开始菜单极简大面板（点击开始菜单顶部搜索栏）**：顶部胶囊搜索框，空态呈现「最近的搜索」+ 快捷图标，输入后自动展开分类 Tab 与右侧富媒体预览区。
- **8 套深浅玻璃皮肤 + 真逐像素透明**：内置亚克力磨砂、毛玻璃云母、液态透明玻璃、极光幻彩、冰白磨砂、浅色云母、极简透明、深邃暗夜，支持 `15%–100%` 实时透明度滑块（基于 DirectComposition，即使系统关闭透明效果依然通透）。
- **无注入系统入口接管**：通过低级键盘/鼠标钩子与 `SetWinEventHook` + UIA，零注入 `explorer.exe` 即可接管 `Win+S`、开始菜单顶部搜索栏与任务栏原生搜索图标。
- **应用实时自动索引 & 优先排序**：扫描开始菜单、桌面可执行 `.lnk` 与 `shell:AppsFolder` UWP 应用，内置 `ReadDirectoryChangesW` 防抖实时监听；“全部”标签下应用严格优先于普通文件展示，粘贴绝对路径则直达文件/目录。
- **Everything IPC 秒搜 + 多目录回退**：自动对接 Everything `WM_COPYDATA` IPC，未运行 Everything 时无缝回退常用目录索引。
- **拼音首字母检索与高亮**：支持 `wx` → 微信、`rwglq` → 任务管理器等拼音首字母打分与 DirectWrite 高亮。
- **内嵌计算器 / 色彩解析 / 富媒体预览**：支持数学表达式（`sqrt(144)+2^3`、`0xFF`）、`#HEX`/`rgb()` 实时色块、图片缩略图与代码前 12 行安全预览。
- **完全兼容旧版配置**：直接沿用 `%APPDATA%\WinSearchX\config.json`（PascalCase 字段）。

## 从源码构建

需要安装 Rust 工具链（`stable-x86_64-pc-windows-msvc` 或 `stable-x86_64-pc-windows-gnu`）：

```powershell
cargo test
cargo build --release
```

生成的可执行文件位于 `target\release\WinSearchX.exe`。

## 开源协议

[MIT License](LICENSE)

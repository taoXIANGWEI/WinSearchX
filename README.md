# WinSearchX

[English](README_EN.md) | 简体中文

[![LINUX DO](https://img.shields.io/badge/Community-LINUX%20DO-1f6feb?style=flat-square)](https://linux.do)

**WinSearchX** 是一款专为 Windows 11 打造的**纯原生 Rust** 桌面搜索引擎替代工具（**Win32 + 软件 Direct2D + `UpdateLayeredWindow` + 内置 NTFS MFT/USN**），**零 D3D11/GPU 驱动依赖、零 WebView2、零 .NET 运行时、零 `explorer.exe` DLL 注入**。

## 为什么开发 WinSearchX？

在部分企业终端安全/透明加密（DLP）环境中，Windows 11 内置搜索（`SearchHost.exe`）因依赖 WebView2 / Edge 进程与脚本组件，极易出现搜索面板空白、卡死或持续转圈。WinSearchX 使用纯原生 Rust 从零构建，彻底绕开浏览器内核与重型 GPU 驱动栈，做到**亚 MB 级单文件、极低常驻内存、隐藏态 0% CPU、100% 免疫脚本/WebView2 故障**。

## 界面预览

| 紧凑极简浮窗（Win+S / 任务栏搜索） | 开始菜单大面板 & 拼音首字母高亮 |
| :---: | :---: |
| ![紧凑极简浮窗](docs/screenshots/01_compact_menu.png) | ![开始菜单大面板与拼音高亮](docs/screenshots/02_start_pinyin_search.png) |
| **实时计算器 & 进制预览** | **外观设置 & 8 套深浅玻璃皮肤** |
| ![实时计算器英雄卡](docs/screenshots/03_start_calc_preview.png) | ![设置面板与皮肤预设](docs/screenshots/04_settings_skins.png) |

## 核心特性（v0.6.0 超轻量渲染 + 内置 NTFS 全盘秒搜）

- **极致轻量（零 D3D11 驱动依赖）**：重构为软件 `ID2D1DCRenderTarget` + 32bpp 预乘 `DIBSection` + `UpdateLayeredWindow`，**彻底移除 `d3d11.dll` / `dxgi.dll` / 显卡驱动编译器加载**；启动延迟创建渲染表面，隐藏态自动释放像素与位图缓冲，空闲 CPU **0.00%**。
- **内置纯原生 NTFS MFT / USN Journal 全盘实时秒搜**：采用紧凑字节池 + FRN 父链动态路径还原，枚举所有本地 NTFS 卷并实时监听 USN 日志（新建/重命名/删除毫秒同步），在管理员模式下**零外部依赖彻底替代 Everything**；非管理员模式无感降级（Everything IPC → 常用目录索引），设置页提供标准 UAC 一键重启启用入口。
- **Win11 26H2 双形态极简设计**（默认 `Win11Adaptive`，可在设置中切回经典启动台）：
  - **紧凑极简浮窗（`Win+S` / `Alt+S` / 任务栏搜索）**：`432×510` DIP 圆角浮窗，底部柔和聚焦搜索框（无通栏蓝线），上方展示最近应用与相对时间 + 系统快捷操作（静音/取消静音）。
  - **开始菜单极简大面板（点击开始菜单顶部搜索栏）**：顶部胶囊搜索框，空态呈现「最近的搜索」+ 快捷图标，输入后自动展开分类 Tab 与右侧富媒体预览区。
- **行内悬浮快捷按钮 & 自绘 Fluent 操作菜单**：悬浮或选中列表行右侧显示 `...` 与 `↗` 快捷按钮；自绘深浅自适应圆角菜单可自然溢出紧凑浮窗边界，支持以管理员身份运行、固定到“开始”屏幕/任务栏、打开文件所在位置、应用设置、卸载、从列表中移除（即时刷新并持久化）及属性/复制等操作。
- **中文输入法自绘优化**：自绘组合拼音主题色下划线并精确定位候选词窗口，彻底消除中文确认重复上屏与白色旧式组合浮框。
- **8 套深浅玻璃皮肤 + 真逐像素透明**：内置亚克力磨砂、毛玻璃云母、液态透明玻璃、极光幻彩、冰白磨砂、浅色云母、极简透明、深邃暗夜，支持 `15%–100%` 实时透明度滑块。
- **无注入系统入口接管**：通过低级键盘/鼠标钩子与 `SetWinEventHook` + UIA，零注入 `explorer.exe` 接管 `Win+S`、开始菜单顶部搜索栏与任务栏原生搜索图标。
- **应用实时自动索引 & 优先排序**：扫描开始菜单、桌面可执行 `.lnk` 与 `shell:AppsFolder` UWP 应用，内置 `ReadDirectoryChangesW` 防抖实时监听；“全部”标签下应用严格优先于普通文件展示，粘贴绝对路径则直达文件/目录。
- **拼音首字母检索与高亮 / 计算器 / 色彩解析 / 富媒体预览**：支持 `wx` → 微信、`rwglq` → 任务管理器等拼音首字母打分与 DirectWrite 高亮、数学表达式（`sqrt(144)+2^3`、`0xFF`）、`#HEX`/`rgb()` 实时色块、图片缩略图与代码前 12 行安全预览。
- **完全兼容旧版配置**：直接沿用 `%APPDATA%\WinSearchX\config.json`（PascalCase 字段）。

## 从源码构建

需要安装 Rust 工具链（`stable-x86_64-pc-windows-msvc` 或 `stable-x86_64-pc-windows-gnu`）：

```powershell
cargo test
cargo build --release
```

生成的可执行文件位于 `target\release\WinSearchX.exe`。

## 社区交流

欢迎前往 **[LINUX DO 社区](https://linux.do)**（真诚、友善、团结、专业，共建你我引以为荣之社区）交流使用体验、反馈问题或讨论优化思路。

## 许可协议

[MIT + No Capture License (MITNC-1.1)](LICENSE)

> 基于 MIT 宽松条款，排除对公众限制 AI 研究或进行不对称 VIP 门控的特定主体，属于源码可用（Source-Available）协议（非 OSI 认证开源）。

# 向日葵硬件状态监测软件 - Windows 版

一个用于监控向日葵智能插座状态的 Windows 桌面应用，支持悬浮窗和系统托盘两种显示方式。

使用 **Rust + egui** 实现：启动快、内存占用低、单文件 exe。
旧版 Python/PyQt6 实现见 [sunplug-monitor-windows](https://gitee.com/aachen0/sunplug-monitor-windows)。

## 功能特性

- 🔌 **实时监控** - 监控向日葵智能插座的功率、电流、电压、日用电量
- 📊 **设备状态** - 实时显示设备在线/离线状态，托盘图标按在线情况变色
- 🪟 **悬浮窗显示** - 无边框玻璃悬浮窗，可拖动、置顶、右键菜单，窗口自动贴合内容
- 📱 **系统托盘** - 最小化到托盘，左键切换显示、右键完整菜单
- 🔑 **Token 管理** - 手动粘贴、CDP 自动抓取（启动 Chrome 登录即捕获）、本地校验、自动刷新
- ⚡ **开机自启动** - 支持 Windows 开机自动启动
- ⚙️ **可配置** - 显示内容、更新间隔等完全可配置
- 🎨 **外观可选** - 跟随系统 / 深色 / 浅色三种主题，悬浮窗保持深色覆盖层风格
- 📎 **窗口吸边** - 拖到屏幕边缘自动吸附隐藏，鼠标移到边缘自动弹出
- 🔔 **功率低告警** - 每设备独立阈值，低于阈值发送 Windows 系统通知（进操作中心，恢复前不重复提醒）
- 🫧 **磨玻璃界面** - 半透明玻璃分层 + Win11 亚克力背景模糊（Win10 自动回退），透明度滑杆调节玻璃浓度

## 安装与构建

### 环境要求

1. 安装 [Rust 工具链](https://rustup.rs/)（rustup + stable，MSVC 目标）
2. Windows 10/11，安装 Visual Studio Build Tools（含 Windows SDK，链接与图标资源编译需要）

### 从源码运行

```powershell
cargo run --release
```

### 打包 exe

```powershell
cargo build --release
```

生成的文件位于 `target\release\sunplug-monitor.exe`：

- **单文件独立 exe** —— 无需任何运行时或附带文件，拷走即可运行
- **已嵌入应用图标**（资源编译，需要 Windows SDK 的 rc.exe）
- **无控制台窗口** —— GUI 子系统，双击直接进入界面
- 已启用 LTO 与符号剥离，体积较小

> 注：未签名的 exe 在其他电脑上首次运行可能触发 SmartScreen 提示（“仍要运行”即可）。
> 正式签名见下方「代码签名」。

## 代码签名（SignPath）

本仓库通过 [SignPath](https://signpath.io) 的 GitHub 集成在 CI 中对 exe 进行 Authenticode 签名，
开源项目可申请免费签名。工作流见 [.github/workflows/release.yml](.github/workflows/release.yml)：

```
cargo build --release → 上传 GitHub Artifact → SignPath 签名 → 下载已签名产物
```

### 一次性配置（SignPath 网页端）

1. 在 [app.signpath.io](https://app.signpath.io) 注册并创建 Organization
2. 安装 [SignPath GitHub App](https://github.com/apps/signpath) 并授权本仓库
3. 创建 Project（slug 建议 `sunplug-monitor`），Trusted Build System 选择 **GitHub.com** 并关联本仓库
4. 创建 Signing Policy（slug 建议 `release`）
5. 生成 **API Token**（具备该 Project 的 submitter 权限）

### 仓库端配置

| 位置 | 名称 | 内容 |
| --- | --- | --- |
| Secrets | `SIGNPATH_API_TOKEN` | 第 5 步生成的 API Token |
| Variables | `SIGNPATH_ORGANIZATION_ID` | Organization ID（SignPath 设置页可见） |

`project-slug` / `signing-policy-slug` 在工作流中默认为 `sunplug-monitor` / `release`，
若网页端取了别的 slug 请同步修改。

### 触发方式

- 推送 `v*` 标签（如 `v0.1.0`）
- 或在 Actions 页手动 `Run workflow`

签名产物在 workflow 运行结果的 `sunplug-monitor-signed` Artifact 中。

## 使用说明

### 首次使用

1. 启动应用后显示悬浮窗（无边框，按住可拖动）
2. 右键悬浮窗 →「打开设置」
3. 在「Token」页签：点「打开登录页并自动抓取」，或手动粘贴 Bearer Token →「测试连接」
4. 切换到「设备」页签刷新设备列表，勾选要显示的设备
5. 点击「保存」

### 获取 Bearer Token

三种方式（设置 → Token 页签）：

1. **自动抓取（推荐）**：点「打开登录页并自动抓取」，程序启动带调试端口的 Chrome
   （独立用户数据目录，不影响日常浏览），在页面完成登录后自动捕获 Token
2. **手动抓取**：若已开着调试模式 Chrome，点「手动抓取已打开的 Chrome」
3. **手动粘贴**：F12 开发者工具 → Network → 复制任意请求
   `Authorization: Bearer` 后的 Token 粘贴（也支持含 `access_token` 的 JSON）

### 悬浮窗操作

| 操作           | 效果                     |
| -------------- | ------------------------ |
| 左键拖动       | 移动窗口；拖到屏幕左/右/上边缘自动吸附隐藏 |
| 悬停屏幕边缘   | 从边缘弹出窗口（弹出后可继续拖动） |
| 右键           | 找到窗口 / 最小化到托盘 / 打开设置 / 退出 |
| 托盘左键单击   | 显示 / 隐藏悬浮窗        |
| 托盘右键菜单   | 显示悬浮窗、找到窗口、刷新数据、设置、退出 |

## 配置文件

```
%USERPROFILE%\.sunplug-monitor\config.json
```

与旧版 Python 实现共用同一配置格式，可无缝迁移。

## 项目结构

```
sunplug-monitor/
├── Cargo.toml               # Rust 依赖与构建配置
├── build.rs                 # 构建时嵌入 exe 图标与版本信息
├── assets/
│   └── app.ico              # 应用图标（多尺寸）
├── .github/workflows/
│   └── release.yml          # 构建 + SignPath 签名工作流
├── src/
│   ├── main.rs              # 入口：窗口参数、启动
│   ├── app.rs               # 应用状态机：悬浮窗/设置切换、托盘、轮询调度
│   ├── config.rs            # 配置读写（与 Python 版格式兼容）
│   ├── api.rs               # 向日葵云端 API 客户端（ureq）
│   ├── token.rs             # JWT 本地校验 / 过期时间
│   ├── poll.rs              # 后台轮询线程（网络请求不阻塞 UI）
│   ├── capture.rs           # CDP Token 自动抓取（tungstenite）
│   ├── snap.rs              # 窗口吸边（吸附/弹出/动画）
│   ├── tray.rs              # 系统托盘：图标变色、菜单、气泡/系统通知
│   ├── theme.rs             # 磨玻璃视觉风格（跟随系统/深色/浅色）
│   ├── ui_floating.rs       # 悬浮窗视图
│   ├── ui_settings.rs       # 设置面板（Token/设备/显示/高级）
│   ├── autostart.rs         # 开机自启动（注册表）
│   └── win.rs               # Win32：亚克力背景模糊、圆角、光标/显示器工作区
└── README.md
```

## 技术栈

- **语言**: Rust（edition 2021）
- **GUI**: [egui / eframe](https://github.com/emilk/egui) 0.38（glow 渲染）
- **网络**: ureq 3（同步，运行于后台线程）
- **CDP**: tungstenite 0.30（WebSocket）
- **托盘**: tray-icon + muda（气泡通知走 Win32 `Shell_NotifyIcon`，系统 Toast 走 PowerShell WinRT）
- **配置**: serde_json（与旧版格式兼容）
- **签名**: SignPath GitHub 集成

## API 端点

| 端点                                     | 用途             |
| ---------------------------------------- | ---------------- |
| `GET /wakeups`                           | 获取智能插座列表 |
| `GET /smartplugs/{id}/electric-online`   | 获取实时电参数   |
| `GET /smartplugs/{id}/electric`          | 获取日用电统计   |
| `POST /authorize/refreshing`             | 刷新 Token       |

（`sl-api.oray.com` 与 `webapi.sunlogin.oray.com`）

## 注意事项

1. **Token 安全** - Token 存储在本地配置文件中，请勿泄露
2. **网络连接** - 需要稳定的网络连接以获取设备状态
3. **更新间隔** - 默认 30 秒更新一次，可在「高级」页签调整（3-300 秒）
4. **Windows 兼容性** - 已针对 Windows 10/11 开发（Win11 下窗口自动圆角与亚克力模糊）

## 故障排除

### 无法连接 API

- 检查网络连接
- 确认 Token 是否有效（设置 → Token 页签可查看状态并测试）
- 尝试「刷新 Token」或重新粘贴 Token

### 悬浮窗不显示

- 右键托盘图标 →「显示 / 隐藏悬浮窗」
- 或托盘菜单 →「找到窗口」

### 设备状态不更新

- 检查设备 ID 是否正确、设备是否在线
- 手动右键 →「刷新数据」

### 中文显示为方框

- 程序已启用系统字体回退（system_fonts），若异常请在 issue 中反馈

## 许可证

MIT License

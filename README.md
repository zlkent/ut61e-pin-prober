# UT61E+ 芯片引脚批量测量与对比工具

[English](README_EN.md) | 简体中文

基于 **UNI-T UT61E+ USB HID 协议** 开发的跨平台（Windows / Linux / macOS）芯片引脚对地阻值与上电电压批量记录软件，支持 **简体中文 / English** 实时切换。

## 界面效果预览

| 主工作台（中文界面 · 24C02 实测示例） | 封装选择与实时排脚预览 |
|:---:|:---:|
| ![主工作台中文界面](docs/images/workbench-zh.png) | ![封装配置与矢量示例图](docs/images/package-dialog-zh.png) |

<details>
<summary>English UI Preview（支持顶栏一键实时切换中英文）</summary>

![English Workbench](docs/images/workbench-en.png)

</details>

## 核心特性

- **多芯片 USB 桥接直连**：兼容市面上常见的 UT61E+ USB 通信芯片：**Silicon Labs CP2110 (`10C4:EA80`)**、**WCH CH9329 / UT-D09 (`1A86:E429`)**、**WCH CH9325 (`1A86:E008`)**。
- **封装可视化与交互画布**：内置 `DIP/SOP`、`QFP/QFN`、`SOT/TO`、`单排/自定义` 4 种封装矢量示例图与实时排脚预览；支持鼠标点击芯片本体快速改名、点击任意引脚立即跳转重测。
- **单手点测 · 抬笔自动切脚**：黑表笔接地，红表笔逐脚点测，软件自动判稳记录；**抬笔回 OL / 0V 后自动切到下一脚**。
- **电容充电 / 波动超时兜底**：遇到大电容充电（读数持续上升）或在路元件导致的阻值波动时，超过设定时间（默认 `2.5s`）自动采样/取中值锁定，并在备注列自动标出趋势区间。
- **双模式提示音（可选择发声端）**：锁定完成、波动兜底、整轮完成可由 **电脑扬声器**、**万用表自身蜂鸣器**（通过无副作用 `GetName 0x5F` 指令触发，不切换档位）或 **两者同时** 提示；切脚时不再多余响铃。
- **全量程表笔短接校零**：短接红黑表笔自动采稳取中位数保存，后续所有电阻量程自动扣除表笔内阻。
- **导出与好板/坏板对比**：支持 JSON 存档（断电测阻值后可上电同一记录追加测电压）、带 UTF-8 BOM 的 Excel CSV、Markdown 报告，以及参考好板自动标红异常引脚。
- **AI 友好的 CLI (`ut61e-cli`)**：全部子命令支持 `--json` 结构化输出与 `--lang zh|en`，方便脚本与 AI 助手直接读取或排查电路板。

---

## 下载与安装（GitHub Releases）

前往本仓库的 **[Releases 页面](https://github.com/zlkent/ut61e-pin-prober/releases)** 下载对应平台的压缩包：

- **Windows (x86_64)**：`ut61e-pin-prober-vX.Y.Z-windows-x86_64.zip`
- **Linux (x86_64)**：`ut61e-pin-prober-vX.Y.Z-linux-x86_64.tar.gz`
- **macOS Apple Silicon (M1/M2/M3/M4)**：`ut61e-pin-prober-vX.Y.Z-macos-aarch64.tar.gz`
- **macOS Intel (x86_64)**：`ut61e-pin-prober-vX.Y.Z-macos-x86_64.tar.gz`

### Linux 免 root 权限配置（udev）

Linux 下普通用户访问 USB HID 设备需要安装 udev 规则（发行包内已附带 `udev/70-ut61e-pin-prober.rules`）：

```bash
sudo cp udev/70-ut61e-pin-prober.rules /etc/udev/rules.d/
sudo udevadm control --reload-rules && sudo udevadm trigger
```

重新插拔 UT61E+ USB 数据线即可生效。

### macOS 首次运行提示

若首次双击或从终端运行被系统 Gatekeeper 拦截，可先执行：

```bash
xattr -dr com.apple.quarantine ./ut61e-gui ./ut61e-cli
```

---

## 从源码编译

确保已安装 Rust 工具链（`rustc` / `cargo`）：

```bash
# 运行全部单元测试
cargo test --workspace

# 编译 Release 版本
cargo build --release --workspace

# 启动桌面 GUI
cargo run --release -p ut61e-gui

# 查看 CLI 帮助
cargo run -p ut61e-cli -- --help
```

> **Linux 编译系统依赖（Ubuntu / Debian）**：
> ```bash
> sudo apt-get install -y pkg-config libudev-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev libfontconfig1-dev
> ```

---

## UT61E+ 使用流程

1. **开启万用表 USB 通讯**：用 USB 线连接 UT61E+ 与电脑，**长按万用表 `USB`（或 `Hz/USB`）键约 2 秒**，屏幕出现 USB 图标。在 GUI 中点击 **“连接 UT61E+”**（无表时可用 **“模拟模式”** 体验完整流程）。
2. **表笔短接校零**：万用表拨到电阻档 `Ω`，点击顶部 **“表笔校零”**，短接红黑表笔即可自动采稳扣减。
   > 建议使用软件全量程扣减，不要同时开启万用表自身的 `REL`。
3. **配置芯片封装**：点击顶部芯片胶囊按钮，选择 `DIP/SOP`、`QFP/QFN`、`SOT/TO` 或 `单排/自定义`，设定脚数、起始脚和测量方向；或直接点击画布中心芯片名称快速改名。
4. **批量点测阻值与电压**：
   - 断电状态下黑表笔接地、红表笔逐脚点测；听到锁定提示音后抬笔，软件自动切下一脚；
   - 遇到 `OL` 空脚或已知为 `0V` 的接地脚，按 **空格键** 强制记录当前值并切脚；
   - 同一芯片上电后将表拨到直流电压 `V⎓` 档继续点测，即可在同一表格中补全所有引脚电压。
5. **切换界面语言**：点击顶部工具栏右上角的 **`EN` / `中文`** 按钮或进入 **⚙ 设置** 即可实时切换中英文界面。

---

## CLI 与 AI 调用示例

```bash
# 1. 列出检测到的 UT61E+ USB HID 设备
ut61e-cli devices --json

# 2. 单次读取当前表笔读数（支持 --lang zh|en 与 --json）
ut61e-cli read --json
ut61e-cli --lang en read --mock --mock-ohm 100.32

# 3. 表笔短接校准 / 手动设值 / 查看校准
ut61e-cli calibrate
ut61e-cli calibrate --set-ohms 0.28 --json
ut61e-cli calibrate --show --json

# 4. 命令行批量点测（可用 --load 在已有阻值记录上追加上电电压）
ut61e-cli probe --chip 24C02 --designator U1 --package dip-sop --pins 8 --start-pin 1 --sound both --out records/24c02.json --json

# 5. 查询记录、导出或对比好板/故障板
ut61e-cli records list --json
ut61e-cli records show records/24c02.json --pin 5 --format json
ut61e-cli records show records/24c02.json --format markdown
ut61e-cli records compare good.json bad.json --ohm-tol-pct 20 --volt-tol-pct 10 --json
```

---

## 致谢与许可

- UT61E+ HID/UART 协议解析参考了 [antoinecellerier/dmm-tools](https://github.com/antoinecellerier/dmm-tools)。
- 本项目基于 [MIT License](LICENSE) 开源。

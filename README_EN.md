# UT61E+ IC Pin Batch Prober & Comparator

English | [简体中文](README.md)

Cross-platform (Windows / Linux / macOS) batch IC pin resistance and powered voltage logger built on the **UNI-T UT61E+ USB HID protocol**, with live **English / 简体中文** UI & CLI switching.

## Screenshots

| Main Workbench (English · 24C02 Example) | Package Setup & Live Pin-Order Preview |
|:---:|:---:|
| ![English Workbench](docs/images/workbench-en.png) | ![Package Setup Dialog](docs/images/package-dialog-en.png) |

<details>
<summary>简体中文界面预览 (Live language switcher in top bar)</summary>

![Chinese Workbench](docs/images/workbench-zh.png)

</details>

## Key Features

- **Multi-Bridge USB Auto-Detection**: Supports **Silicon Labs CP2110 (`10C4:EA80`)**, **WCH CH9329 / UT-D09 (`1A86:E429`)**, and **WCH CH9325 (`1A86:E008`)** cables with automatic frame-recovery and reconnect.
- **Interactive Package Canvas**: Visual layouts for `DIP/SOP`, `QFP/QFN`, `SOT/TO`, and `Single Row / Custom` with live pin-order preview. Click the IC body name to rename quickly, or click any pin pad to jump and re-probe.
- **One-Hand Probing & Auto-Lift Advance**: Keep the black lead on GND and probe pin by pin. Once a reading stabilizes and locks, lifting the probe back to `OL` / `0V` automatically advances to the next pin.
- **Capacitor & Fluctuation Auto-Lock**: When probing capacitive rails (steadily rising resistance) or noisy nodes, the FSM locks automatically after a configurable timeout (default `2.5s`) and annotates the trend/range in pin notes.
- **Configurable Audio Feedback**: Choose **PC Audio**, **Meter Buzzer** (triggered via side-effect-free `GetName 0x5F` without altering range/mode), **Both**, or **Mute**. Beeps only on capture/completion/error (silent on pin advance).
- **Full-Range Probe Lead Zeroing**: Short probe tips together to calibrate lead resistance via median sampling and subtract it across all Ω ranges.
- **Export & Good-Board Comparison**: Save/resume JSON sessions (measure power-off resistance first, then append power-on voltage), export UTF-8 BOM CSV or Markdown reports, and compare against a reference good board.
- **AI-Friendly CLI (`ut61e-cli`)**: Every subcommand supports `--json` structured output and `--lang en|zh` for scripts and AI assistants.

---

## Download (GitHub Releases)

Download pre-built binaries from the **[Releases page](https://github.com/zlkent/ut61e-pin-prober/releases)**:

- **Windows (x86_64)**: `ut61e-pin-prober-vX.Y.Z-windows-x86_64.zip`
- **Linux (x86_64)**: `ut61e-pin-prober-vX.Y.Z-linux-x86_64.tar.gz`
- **macOS Apple Silicon (arm64)**: `ut61e-pin-prober-vX.Y.Z-macos-aarch64.tar.gz`
- **macOS Intel (x86_64)**: `ut61e-pin-prober-vX.Y.Z-macos-x86_64.tar.gz`

### Linux udev Rules (Non-Root Access)

Install the included `udev/70-ut61e-pin-prober.rules` file on Linux:

```bash
sudo cp udev/70-ut61e-pin-prober.rules /etc/udev/rules.d/
sudo udevadm control --reload-rules && sudo udevadm trigger
```

Unplug and replug the UT61E+ USB cable afterwards.

### macOS Gatekeeper Note

If macOS blocks the unsigned downloaded binaries on first launch:

```bash
xattr -dr com.apple.quarantine ./ut61e-gui ./ut61e-cli
```

---

## Build from Source

Install the Rust toolchain (`rustc` / `cargo`):

```bash
# Run all unit tests
cargo test --workspace

# Build release binaries
cargo build --release --workspace

# Launch desktop GUI
cargo run --release -p ut61e-gui

# Show CLI help
cargo run -p ut61e-cli -- --help
```

> **Linux build dependencies (Ubuntu / Debian)**:
> ```bash
> sudo apt-get install -y pkg-config libudev-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev libfontconfig1-dev
> ```

---

## Quick Workflow

1. **Connect UT61E+**: Connect the USB cable and **long-press the `USB` (or `Hz/USB`) button on the meter for ~2 seconds** until the USB icon appears. Click **Connect UT61E+** in the GUI (or **Mock Mode** to try without hardware).
2. **Zero Probe Leads**: Switch meter to Resistance (`Ω`), click **Lead Zero**, short both tips firmly together, and run auto calibration.
   > Tip: Prefer software lead subtraction rather than hardware `REL` on the meter so zeroing isn't applied twice.
3. **Configure IC Package**: Click the IC pill in the top bar to pick `DIP/SOP`, `QFP/QFN`, `SOT/TO`, or `Single Row`, set pin count, start pin, and direction. Click the IC name on the canvas anytime to rename it.
4. **Probe Resistance & Voltage**:
   - Power off the board, keep black lead on GND, and probe each pin with the red lead. Lift on the beep to advance automatically.
   - Press **Space** to force-capture `OL` pins or `0V` GND pins during the voltage pass.
   - Switch to `DC V` after powering on and probe into the same session to record both Ω and V side-by-side.
5. **Switch Language**: Click **`EN` / `中文`** in the top-right bar or open **⚙ Settings** to switch between English and Simplified Chinese on the fly.

---

## CLI & AI Usage

```bash
# 1. List detected UT61E+ USB HID devices
ut61e-cli --lang en devices --json

# 2. Read live measurement (calibrated, JSON)
ut61e-cli --lang en read --json
ut61e-cli --lang en read --mock --mock-ohm 100.32

# 3. Auto / manual probe lead calibration
ut61e-cli --lang en calibrate
ut61e-cli --lang en calibrate --set-ohms 0.28 --json
ut61e-cli --lang en calibrate --show --json

# 4. Batch probe session (use --load to append voltage onto an existing Ω record)
ut61e-cli --lang en probe --chip 24C02 --designator U1 --package dip-sop --pins 8 --start-pin 1 --sound both --out records/24c02.json --json

# 5. Inspect, export, or compare against a reference board
ut61e-cli --lang en records list --json
ut61e-cli --lang en records show records/24c02.json --pin 5 --format json
ut61e-cli --lang en records show records/24c02.json --format markdown
ut61e-cli --lang en records compare good.json bad.json --ohm-tol-pct 20 --volt-tol-pct 10 --json
```

---

## Credits & License

- UT61E+ HID/UART framing & mode decoding inspired by [antoinecellerier/dmm-tools](https://github.com/antoinecellerier/dmm-tools).
- Licensed under the [MIT License](LICENSE).

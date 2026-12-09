#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod chip_view;
mod worker;

use app::Ut61eApp;
use eframe::egui;
use egui::{Color32, Rounding, Stroke, Vec2};
use std::path::PathBuf;
use ut61e_core::i18n::{Language, tr};
use ut61e_core::storage::load_app_config;

#[derive(Debug, Clone, Default)]
pub struct LaunchOptions {
    pub session_path: Option<PathBuf>,
    pub lang_override: Option<Language>,
    pub auto_mock: bool,
    pub mock_ohm: Option<f64>,
    pub open_dialog: Option<String>,
    pub screenshot_bmp: Option<PathBuf>,
}

fn parse_launch_options() -> LaunchOptions {
    let mut opts = LaunchOptions::default();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--mock" => opts.auto_mock = true,
            "--lang" => {
                if let Some(val) = args.next() {
                    opts.lang_override = Language::from_code(&val);
                }
            }
            s if s.starts_with("--lang=") => {
                opts.lang_override = Language::from_code(&s["--lang=".len()..]);
            }
            s if !s.starts_with('-') && opts.session_path.is_none() => {
                opts.session_path = Some(PathBuf::from(s));
            }
            _ => {}
        }
    }
    if let Ok(v) = std::env::var("UT61E_MOCK_OHM") {
        if let Ok(ohms) = v.trim().parse::<f64>() {
            opts.mock_ohm = Some(ohms);
        }
    }
    if let Ok(dlg) = std::env::var("UT61E_OPEN_DIALOG") {
        let trimmed = dlg.trim();
        if !trimmed.is_empty() {
            opts.open_dialog = Some(trimmed.to_string());
        }
    }
    if let Ok(bmp) = std::env::var("UT61E_SCREENSHOT_BMP") {
        let trimmed = bmp.trim();
        if !trimmed.is_empty() {
            opts.screenshot_bmp = Some(PathBuf::from(trimmed));
        }
    }
    opts
}

fn setup_cjk_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let candidates = [
        // Windows
        r"C:\Windows\Fonts\msyh.ttc",
        r"C:\Windows\Fonts\msyh.ttf",
        r"C:\Windows\Fonts\simhei.ttf",
        r"C:\Windows\Fonts\simsun.ttc",
        // macOS
        "/System/Library/Fonts/PingFang.ttc",
        "/System/Library/Fonts/STHeiti Medium.ttc",
        "/System/Library/Fonts/Hiragino Sans GB.ttc",
        "/Library/Fonts/Arial Unicode.ttf",
        // Linux
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
    ];

    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert("chinese_sys".to_owned(), egui::FontData::from_owned(bytes));
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, "chinese_sys".to_owned());
            fonts
                .families
                .entry(egui::FontFamily::Monospace)
                .or_default()
                .push("chinese_sys".to_owned());
            break;
        }
    }

    ctx.set_fonts(fonts);
}

fn setup_theme(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    let mut visuals = egui::Visuals::dark();

    let bg_canvas = Color32::from_rgb(0x14, 0x17, 0x1E);
    let bg_panel = Color32::from_rgb(0x1B, 0x20, 0x2A);
    let bg_widget = Color32::from_rgb(0x23, 0x29, 0x36);
    let bg_hover = Color32::from_rgb(0x2D, 0x35, 0x46);
    let border_col = Color32::from_rgb(0x2E, 0x36, 0x48);

    visuals.window_fill = bg_panel;
    visuals.panel_fill = bg_canvas;
    visuals.faint_bg_color = Color32::from_rgb(0x18, 0x1C, 0x25);
    visuals.extreme_bg_color = Color32::from_rgb(0x0F, 0x12, 0x18);

    visuals.window_rounding = Rounding::same(8.0);
    visuals.window_stroke = Stroke::new(1.0_f32, border_col);

    visuals.widgets.noninteractive.bg_fill = bg_panel;
    visuals.widgets.noninteractive.weak_bg_fill = bg_panel;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, border_col);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(218, 224, 236));
    visuals.widgets.noninteractive.rounding = Rounding::same(6.0);

    visuals.widgets.inactive.bg_fill = bg_widget;
    visuals.widgets.inactive.weak_bg_fill = bg_widget;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, border_col);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(232, 236, 245));
    visuals.widgets.inactive.rounding = Rounding::same(6.0);

    visuals.widgets.hovered.bg_fill = bg_hover;
    visuals.widgets.hovered.weak_bg_fill = bg_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.2_f32, Color32::from_rgb(90, 145, 225));
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.5_f32, Color32::WHITE);
    visuals.widgets.hovered.rounding = Rounding::same(6.0);

    visuals.widgets.active.bg_fill = Color32::from_rgb(45, 92, 162);
    visuals.widgets.active.weak_bg_fill = Color32::from_rgb(45, 92, 162);
    visuals.widgets.active.bg_stroke = Stroke::new(1.2_f32, Color32::from_rgb(130, 185, 255));
    visuals.widgets.active.fg_stroke = Stroke::new(1.5_f32, Color32::WHITE);
    visuals.widgets.active.rounding = Rounding::same(6.0);

    visuals.selection.bg_fill = Color32::from_rgb(46, 108, 192);
    visuals.selection.stroke = Stroke::new(1.0_f32, Color32::from_rgb(130, 190, 255));
    visuals.override_text_color = Some(Color32::from_rgb(232, 237, 246));

    style.visuals = visuals;
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    style.spacing.button_padding = Vec2::new(10.0, 5.0);
    style.spacing.window_margin = egui::Margin::same(14.0);

    ctx.set_theme(egui::Theme::Dark);
    ctx.set_style_of(egui::Theme::Dark, style.clone());
    ctx.set_style_of(egui::Theme::Light, style);
}

pub fn window_title_for_lang(lang: Language) -> &'static str {
    tr(
        lang,
        "UT61E+ 芯片引脚批量测量与对比工具",
        "UT61E+ IC Pin Batch Prober & Comparator",
    )
}

fn main() -> eframe::Result<()> {
    let initial_cfg = load_app_config();
    let launch = parse_launch_options();
    let title_lang = launch.lang_override.unwrap_or(initial_cfg.language);
    let title = window_title_for_lang(title_lang);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(title)
            .with_inner_size([1360.0, 820.0])
            .with_min_inner_size([1024.0, 660.0]),
        ..Default::default()
    };

    eframe::run_native(
        "ut61e-pin-prober",
        options,
        Box::new(move |cc| {
            setup_cjk_fonts(&cc.egui_ctx);
            setup_theme(&cc.egui_ctx);
            Ok(Box::new(Ut61eApp::new(cc, launch)))
        }),
    )
}

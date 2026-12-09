use egui::{Align2, Color32, FontId, Pos2, Rect, Response, Rounding, Sense, Stroke, Ui, Vec2};
use std::collections::HashMap;
use ut61e_core::chip::{ChipConfig, ChipSession, PackageType, PinRecord};
use ut61e_core::i18n::{Language, tr};
use ut61e_core::storage::{CompareReport, PinDiffStatus};

#[derive(Clone, Copy)]
enum PinSide {
    Left,
    Right,
    Bottom,
    Top,
    Inline,
}

struct PinGeometry {
    pin: u32,
    pad_rect: Rect,
    text_pos: Pos2,
    text_align: Align2,
    side: PinSide,
}

pub enum ChipViewAction {
    JumpToPin(u32),
    EditChipName,
}

/// 在给定画布区域绘制芯片封装图及各引脚实时阻值/电压状态；支持点击引脚跳转及点击中心名称改名
pub fn draw_chip_package(
    ui: &mut Ui,
    session: &ChipSession,
    current_pin: Option<u32>,
    compare: Option<&CompareReport>,
    lang: Language,
) -> Option<ChipViewAction> {
    let available = ui.available_size();
    let desired = Vec2::new(available.x.max(380.0), available.y.max(320.0));
    let (response, painter) = ui.allocate_painter(desired, Sense::hover());
    let canvas = response.rect;

    // 背景底板
    painter.rect_filled(canvas, Rounding::same(8.0), Color32::from_rgb(20, 24, 32));
    painter.rect_stroke(
        canvas,
        Rounding::same(8.0),
        Stroke::new(1.0_f32, Color32::from_rgb(46, 54, 72)),
    );

    let pin_map: HashMap<u32, &PinRecord> = session.pins.iter().map(|p| (p.pin, p)).collect();
    let diff_map: HashMap<u32, PinDiffStatus> = compare
        .map(|rep| rep.rows.iter().map(|r| (r.pin, r.status)).collect())
        .unwrap_or_default();

    let mut body_rect = Rect::NOTHING;
    let mut pin1_marker = None;
    let geometries = compute_layout(
        canvas,
        session.chip.package,
        session.chip.pin_count.max(1),
        false,
        &mut body_rect,
        &mut pin1_marker,
    );

    let mut action: Option<ChipViewAction> = None;

    // 中心芯片名称可点击区域（仅当绘制了芯片本体时启用）
    let mut name_hovered = false;
    if session.chip.package != PackageType::SingleRow && body_rect.is_positive() {
        let hit_w = (body_rect.width() - 20.0).clamp(60.0, 180.0);
        let hit_h = (body_rect.height() - 24.0).clamp(36.0, 64.0);
        let name_rect = Rect::from_center_size(body_rect.center(), Vec2::new(hit_w, hit_h));
        let name_resp = ui.interact(
            name_rect,
            ui.make_persistent_id("chip_body_name_edit"),
            Sense::click(),
        );
        name_hovered = name_resp.hovered();
        if name_hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if name_resp.clicked() {
            action = Some(ChipViewAction::EditChipName);
        }
        name_resp.on_hover_text(tr(
            lang,
            "点击快速修改芯片名称 / 位号",
            "Click to rename IC / designator",
        ));
    }

    let body_subtitle = match lang {
        Language::ZhCn => format!("{} · {}脚", session.chip.designator, session.chip.pin_count),
        Language::EnUs => format!("{} · {} pins", session.chip.designator, session.chip.pin_count),
    };
    draw_package_body(
        &painter,
        session.chip.package,
        body_rect,
        pin1_marker,
        &session.chip.name,
        &body_subtitle,
    );

    if name_hovered && body_rect.is_positive() {
        let hit_w = (body_rect.width() - 20.0).clamp(60.0, 180.0);
        let hit_h = (body_rect.height() - 24.0).clamp(36.0, 64.0);
        let name_rect = Rect::from_center_size(body_rect.center(), Vec2::new(hit_w, hit_h));
        painter.rect_stroke(
            name_rect,
            Rounding::same(5.0),
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(130, 185, 255, 160)),
        );
    }

    for geom in geometries {
        let rec = pin_map.get(&geom.pin).copied();
        let diff_status = diff_map.get(&geom.pin).copied();
        let is_current = current_pin == Some(geom.pin);

        let has_r = rec.is_some_and(|r| r.resistance.is_some());
        let has_v = rec.is_some_and(|r| r.voltage.is_some());

        let mut fill = match (has_r, has_v) {
            (true, true) => Color32::from_rgb(44, 134, 84),   // 阻值+电压全完成：绿
            (true, false) => Color32::from_rgb(36, 114, 150), // 仅阻值：青蓝
            (false, true) => Color32::from_rgb(172, 126, 36), // 仅电压：琥珀
            (false, false) => Color32::from_rgb(62, 70, 86),  // 未测：灰
        };
        let mut stroke = Stroke::new(1.0_f32, Color32::from_rgb(122, 132, 152));

        if let Some(st) = diff_status {
            if st.is_abnormal() {
                stroke = Stroke::new(2.2_f32, Color32::from_rgb(245, 86, 86));
            }
        }
        if is_current {
            fill = Color32::from_rgb(235, 130, 32);
            stroke = Stroke::new(2.4_f32, Color32::from_rgb(255, 228, 130));
            // 外层光圈提示当前待测引脚
            painter.rect_stroke(
                geom.pad_rect.expand(3.0),
                Rounding::same(5.0),
                Stroke::new(1.4_f32, Color32::from_rgba_unmultiplied(255, 200, 90, 140)),
            );
        }

        let pin_resp = ui.interact(
            geom.pad_rect,
            ui.make_persistent_id(("chip_pin", geom.pin)),
            Sense::click(),
        );
        if pin_resp.hovered() {
            stroke = Stroke::new(2.0_f32, Color32::WHITE);
        }
        if pin_resp.clicked() {
            action = Some(ChipViewAction::JumpToPin(geom.pin));
        }

        painter.rect_filled(geom.pad_rect, Rounding::same(3.5), fill);
        painter.rect_stroke(geom.pad_rect, Rounding::same(3.5), stroke);

        let num_font = if geom.pad_rect.height() < 16.0 || geom.pad_rect.width() < 18.0 {
            9.5
        } else if geom.pad_rect.height() >= 26.0 {
            13.5
        } else {
            11.5
        };
        painter.text(
            geom.pad_rect.center(),
            Align2::CENTER_CENTER,
            format!("{}", geom.pin),
            FontId::monospace(num_font),
            Color32::WHITE,
        );

        if let Some(r) = rec {
            let summary = format_pin_badge(r);
            if !summary.is_empty() {
                let text_color = if is_current {
                    Color32::from_rgb(255, 224, 130)
                } else if diff_status.is_some_and(|s| s.is_abnormal()) {
                    Color32::from_rgb(255, 130, 130)
                } else {
                    Color32::from_rgb(208, 216, 232)
                };
                painter.text(
                    geom.text_pos,
                    geom.text_align,
                    summary,
                    FontId::proportional(11.0),
                    text_color,
                );
            }
        }

        pin_resp.on_hover_ui(|ui| {
            let label = rec.map(|r| r.label.as_str()).unwrap_or("-");
            match lang {
                Language::ZhCn => ui.label(format!("第 {} 脚 ({label})", geom.pin)),
                Language::EnUs => ui.label(format!("Pin {} ({label})", geom.pin)),
            };
            if let Some(r) = rec {
                let unmeasured = tr(lang, "未测", "Not measured");
                let r_str = r
                    .resistance
                    .as_ref()
                    .map(|x| x.display_text_lang(lang))
                    .unwrap_or_else(|| unmeasured.to_string());
                let v_str = r
                    .voltage
                    .as_ref()
                    .map(|x| x.display_text())
                    .unwrap_or_else(|| unmeasured.to_string());
                match lang {
                    Language::ZhCn => {
                        ui.label(format!("对地阻值: {r_str}"));
                        ui.label(format!("上电电压: {v_str}"));
                    }
                    Language::EnUs => {
                        ui.label(format!("Resistance to GND: {r_str}"));
                        ui.label(format!("Powered Voltage: {v_str}"));
                    }
                }
                if r.is_likely_gnd() {
                    ui.colored_label(
                        Color32::LIGHT_BLUE,
                        tr(
                            lang,
                            "提示: 对地阻值 < 5Ω，疑似 GND 引脚",
                            "Hint: Resistance < 5Ω, likely GND pin",
                        ),
                    );
                }
                if !r.note.is_empty() {
                    ui.label(format!("{}: {}", tr(lang, "备注", "Note"), r.note));
                }
            }
            if let Some(st) = diff_status {
                ui.label(format!(
                    "{}: {}",
                    tr(lang, "对比状态", "Compare"),
                    st.label(lang)
                ));
            }
            ui.weak(tr(
                lang,
                "点击此引脚可立即跳转并重测",
                "Click this pin to jump & re-probe",
            ));
        });

        let _ = geom.side;
    }

    // 底部图例
    let legend_pos = Pos2::new(canvas.left() + 14.0, canvas.bottom() - 10.0);
    painter.text(
        legend_pos,
        Align2::LEFT_BOTTOM,
        tr(
            lang,
            "图例: 橙=当前脚  绿=阻压全测  青=仅阻值  黄=仅电压  灰=未测  红框=对比异常（点击引脚可跳转重测）",
            "Legend: Orange=Current  Green=Ω+V  Cyan=Ω Only  Amber=V Only  Gray=Empty  Red Border=Mismatch (Click pin to jump)",
        ),
        FontId::proportional(11.0),
        Color32::from_rgb(148, 158, 178),
    );

    action
}

/// 绘制 4 种封装的可选示例图卡片（用于芯片配置弹窗）
pub fn draw_package_thumbnail(ui: &mut Ui, pkg: PackageType, selected: bool, lang: Language) -> Response {
    let size = Vec2::new(146.0, 112.0);
    let (response, painter) = ui.allocate_painter(size, Sense::click());
    let rect = response.rect;

    let bg = if selected {
        Color32::from_rgb(30, 52, 84)
    } else if response.hovered() {
        Color32::from_rgb(34, 41, 54)
    } else {
        Color32::from_rgb(24, 29, 39)
    };
    let border = if selected {
        Stroke::new(2.0_f32, Color32::from_rgb(95, 170, 255))
    } else if response.hovered() {
        Stroke::new(1.4_f32, Color32::from_rgb(110, 145, 195))
    } else {
        Stroke::new(1.0_f32, Color32::from_rgb(54, 62, 80))
    };

    painter.rect_filled(rect, Rounding::same(8.0), bg);
    painter.rect_stroke(rect, Rounding::same(8.0), border);

    // 缩略图绘制区
    let icon_area = Rect::from_min_max(
        Pos2::new(rect.left() + 8.0, rect.top() + 8.0),
        Pos2::new(rect.right() - 8.0, rect.bottom() - 34.0),
    );
    let c = icon_area.center();
    let body_col = Color32::from_rgb(56, 63, 78);
    let body_stroke = Stroke::new(1.2_f32, Color32::from_rgb(140, 150, 172));
    let pin_col = Color32::from_rgb(185, 198, 218);
    let pin1_col = Color32::from_rgb(245, 180, 65);
    let label_col = Color32::from_rgb(190, 200, 220);

    match pkg {
        PackageType::DipSop => {
            let body = Rect::from_center_size(c, Vec2::new(40.0, 52.0));
            painter.rect_filled(body, Rounding::same(3.0), body_col);
            painter.rect_stroke(body, Rounding::same(3.0), body_stroke);
            // 缺口与 1 脚圆点
            painter.circle_filled(Pos2::new(body.center().x, body.top()), 5.0, bg);
            painter.circle_stroke(Pos2::new(body.center().x, body.top()), 5.0, body_stroke);
            painter.circle_filled(Pos2::new(body.left() + 7.0, body.top() + 8.0), 2.5, pin1_col);

            for i in 0..4 {
                let y = body.top() + 8.0 + i as f32 * 12.0;
                let left_pin = Rect::from_center_size(Pos2::new(body.left() - 6.0, y), Vec2::new(10.0, 5.5));
                let right_pin = Rect::from_center_size(Pos2::new(body.right() + 6.0, y), Vec2::new(10.0, 5.5));
                painter.rect_filled(left_pin, Rounding::same(1.5), if i == 0 { pin1_col } else { pin_col });
                painter.rect_filled(right_pin, Rounding::same(1.5), pin_col);
            }
            painter.text(Pos2::new(body.left() - 15.0, body.top() + 8.0), Align2::RIGHT_CENTER, "1", FontId::monospace(9.5), pin1_col);
            painter.text(Pos2::new(body.left() - 15.0, body.bottom() - 8.0), Align2::RIGHT_CENTER, "4", FontId::monospace(9.5), label_col);
            painter.text(Pos2::new(body.right() + 15.0, body.bottom() - 8.0), Align2::LEFT_CENTER, "5", FontId::monospace(9.5), label_col);
            painter.text(Pos2::new(body.right() + 15.0, body.top() + 8.0), Align2::LEFT_CENTER, "8", FontId::monospace(9.5), label_col);
        }
        PackageType::QfpQfn => {
            let body = Rect::from_center_size(c, Vec2::splat(40.0));
            painter.rect_filled(body, Rounding::same(3.0), body_col);
            painter.rect_stroke(body, Rounding::same(3.0), body_stroke);
            painter.circle_filled(Pos2::new(body.left() + 7.0, body.top() + 7.0), 2.5, pin1_col);

            for i in 0..3 {
                let offset = 9.0 + i as f32 * 11.0;
                // 左
                painter.rect_filled(
                    Rect::from_center_size(Pos2::new(body.left() - 5.5, body.top() + offset), Vec2::new(9.0, 4.5)),
                    Rounding::same(1.0),
                    if i == 0 { pin1_col } else { pin_col },
                );
                // 下
                painter.rect_filled(
                    Rect::from_center_size(Pos2::new(body.left() + offset, body.bottom() + 5.5), Vec2::new(4.5, 9.0)),
                    Rounding::same(1.0),
                    pin_col,
                );
                // 右
                painter.rect_filled(
                    Rect::from_center_size(Pos2::new(body.right() + 5.5, body.bottom() - offset), Vec2::new(9.0, 4.5)),
                    Rounding::same(1.0),
                    pin_col,
                );
                // 上
                painter.rect_filled(
                    Rect::from_center_size(Pos2::new(body.right() - offset, body.top() - 5.5), Vec2::new(4.5, 9.0)),
                    Rounding::same(1.0),
                    pin_col,
                );
            }
            painter.text(Pos2::new(body.left() - 13.0, body.top() + 9.0), Align2::RIGHT_CENTER, "1", FontId::monospace(9.5), pin1_col);
            painter.text(Pos2::new(body.left() + 9.0, body.bottom() + 12.0), Align2::CENTER_TOP, "4", FontId::monospace(9.5), label_col);
            painter.text(Pos2::new(body.right() + 13.0, body.bottom() - 9.0), Align2::LEFT_CENTER, "7", FontId::monospace(9.5), label_col);
        }
        PackageType::SotTo => {
            let body = Rect::from_center_size(c, Vec2::new(50.0, 30.0));
            painter.rect_filled(body, Rounding::same(3.0), body_col);
            painter.rect_stroke(body, Rounding::same(3.0), body_stroke);
            painter.circle_filled(Pos2::new(body.left() + 8.0, body.bottom() - 7.0), 2.3, pin1_col);

            let p1 = Rect::from_center_size(Pos2::new(body.left() + 12.0, body.bottom() + 6.0), Vec2::new(9.0, 10.0));
            let p2 = Rect::from_center_size(Pos2::new(body.right() - 12.0, body.bottom() + 6.0), Vec2::new(9.0, 10.0));
            let p3 = Rect::from_center_size(Pos2::new(body.center().x, body.top() - 6.0), Vec2::new(9.0, 10.0));
            painter.rect_filled(p1, Rounding::same(1.5), pin1_col);
            painter.rect_filled(p2, Rounding::same(1.5), pin_col);
            painter.rect_filled(p3, Rounding::same(1.5), pin_col);

            painter.text(Pos2::new(p1.center().x - 10.0, p1.center().y), Align2::RIGHT_CENTER, "1", FontId::monospace(9.5), pin1_col);
            painter.text(Pos2::new(p2.center().x + 10.0, p2.center().y), Align2::LEFT_CENTER, "2", FontId::monospace(9.5), label_col);
            painter.text(Pos2::new(p3.center().x + 10.0, p3.center().y), Align2::LEFT_CENTER, "3", FontId::monospace(9.5), label_col);
        }
        PackageType::SingleRow => {
            for i in 0..5 {
                let x = c.x - 40.0 + i as f32 * 20.0;
                let pad = Rect::from_center_size(Pos2::new(x, c.y - 4.0), Vec2::new(13.0, 15.0));
                painter.rect_filled(pad, Rounding::same(2.5), if i == 0 { pin1_col } else { pin_col });
                painter.text(
                    Pos2::new(x, pad.bottom() + 5.0),
                    Align2::CENTER_TOP,
                    format!("{}", i + 1),
                    FontId::monospace(9.5),
                    if i == 0 { pin1_col } else { label_col },
                );
            }
        }
    }

    // 底部名称与说明
    painter.text(
        Pos2::new(rect.center().x, rect.bottom() - 20.0),
        Align2::CENTER_CENTER,
        pkg.short_label(lang),
        FontId::proportional(12.5),
        if selected { Color32::WHITE } else { Color32::from_rgb(220, 226, 238) },
    );
    painter.text(
        Pos2::new(rect.center().x, rect.bottom() - 7.0),
        Align2::CENTER_CENTER,
        pkg.subtitle(lang),
        FontId::proportional(10.0),
        Color32::from_rgb(150, 162, 184),
    );

    response
}

/// 在芯片配置弹窗右侧绘制实时排列与起始脚/方向预览图
pub fn draw_chip_preview(ui: &mut Ui, chip: &ChipConfig, lang: Language) {
    let desired = Vec2::new(260.0, 230.0);
    let (response, painter) = ui.allocate_painter(desired, Sense::hover());
    let canvas = response.rect;

    painter.rect_filled(canvas, Rounding::same(8.0), Color32::from_rgb(18, 22, 30));
    painter.rect_stroke(
        canvas,
        Rounding::same(8.0),
        Stroke::new(1.0_f32, Color32::from_rgb(48, 56, 74)),
    );

    let count = chip.pin_count.max(1);
    let order = chip.ordered_pins();
    let start_pin = order.first().copied();
    let second_pin = order.get(1).copied();

    let mut body_rect = Rect::NOTHING;
    let mut pin1_marker = None;
    let geometries = compute_layout(
        canvas,
        chip.package,
        count,
        true,
        &mut body_rect,
        &mut pin1_marker,
    );

    let preview_title = if chip.name.trim().is_empty() {
        tr(lang, "芯片预览", "IC Preview")
    } else {
        &chip.name
    };
    let preview_sub = match lang {
        Language::ZhCn => format!("{}脚", count),
        Language::EnUs => format!("{count} pins"),
    };
    draw_package_body(
        &painter,
        chip.package,
        body_rect,
        pin1_marker,
        preview_title,
        &preview_sub,
    );

    for geom in geometries {
        let is_start = start_pin == Some(geom.pin);
        let is_second = second_pin == Some(geom.pin);
        let (fill, stroke) = if is_start {
            (
                Color32::from_rgb(235, 130, 32),
                Stroke::new(2.0_f32, Color32::from_rgb(255, 228, 130)),
            )
        } else if is_second {
            (
                Color32::from_rgb(36, 128, 168),
                Stroke::new(1.5_f32, Color32::from_rgb(130, 220, 255)),
            )
        } else {
            (
                Color32::from_rgb(64, 72, 88),
                Stroke::new(0.8_f32, Color32::from_rgb(112, 122, 142)),
            )
        };

        painter.rect_filled(geom.pad_rect, Rounding::same(2.5), fill);
        painter.rect_stroke(geom.pad_rect, Rounding::same(2.5), stroke);

        if geom.pad_rect.width() >= 12.0 && geom.pad_rect.height() >= 10.0 {
            painter.text(
                geom.pad_rect.center(),
                Align2::CENTER_CENTER,
                format!("{}", geom.pin),
                FontId::monospace(8.5),
                Color32::WHITE,
            );
        }

        if is_start {
            let start_txt = match lang {
                Language::ZhCn => format!("起({})", geom.pin),
                Language::EnUs => format!("S({})", geom.pin),
            };
            painter.text(
                geom.text_pos,
                geom.text_align,
                start_txt,
                FontId::proportional(10.0),
                Color32::from_rgb(255, 210, 100),
            );
        } else if is_second {
            let sec_txt = match lang {
                Language::ZhCn => format!("②({})", geom.pin),
                Language::EnUs => format!("#2({})", geom.pin),
            };
            painter.text(
                geom.text_pos,
                geom.text_align,
                sec_txt,
                FontId::proportional(9.5),
                Color32::from_rgb(130, 220, 255),
            );
        }
    }

    painter.text(
        Pos2::new(canvas.left() + 8.0, canvas.bottom() - 6.0),
        Align2::LEFT_BOTTOM,
        tr(lang, "橙=起始脚  青=下一脚(走向)", "Orange=Start  Cyan=Next Pin"),
        FontId::proportional(10.0),
        Color32::from_rgb(148, 158, 178),
    );
}

fn draw_package_body(
    painter: &egui::Painter,
    pkg: PackageType,
    body_rect: Rect,
    pin1_marker: Option<Pos2>,
    title: &str,
    subtitle: &str,
) {
    if pkg == PackageType::SingleRow || !body_rect.is_positive() {
        return;
    }

    painter.rect_filled(body_rect, Rounding::same(6.0), Color32::from_rgb(40, 45, 56));
    painter.rect_stroke(
        body_rect,
        Rounding::same(6.0),
        Stroke::new(1.5_f32, Color32::from_rgb(104, 114, 134)),
    );

    if pkg == PackageType::DipSop {
        let notch_center = Pos2::new(body_rect.center().x, body_rect.top());
        let r = (body_rect.width() * 0.08).clamp(5.0, 9.0);
        painter.circle_filled(notch_center, r, Color32::from_rgb(20, 24, 32));
        painter.circle_stroke(
            notch_center,
            r,
            Stroke::new(1.2_f32, Color32::from_rgb(104, 114, 134)),
        );
    }

    if let Some(dot) = pin1_marker {
        let r = (body_rect.width() * 0.04).clamp(3.0, 4.5);
        painter.circle_filled(dot, r, Color32::from_rgb(245, 180, 65));
    }

    let title_size = if body_rect.width() < 100.0 {
        11.5
    } else if body_rect.width() >= 200.0 {
        18.0
    } else {
        15.0
    };
    let sub_size = if body_rect.width() < 100.0 {
        10.0
    } else if body_rect.width() >= 200.0 {
        13.5
    } else {
        12.0
    };
    painter.text(
        body_rect.center() - Vec2::new(0.0, sub_size * 0.7),
        Align2::CENTER_CENTER,
        title,
        FontId::proportional(title_size),
        Color32::from_rgb(235, 238, 245),
    );
    painter.text(
        body_rect.center() + Vec2::new(0.0, title_size * 0.75),
        Align2::CENTER_CENTER,
        subtitle,
        FontId::proportional(sub_size),
        Color32::from_rgb(165, 174, 192),
    );
}

fn format_pin_badge(rec: &PinRecord) -> String {
    match (&rec.resistance, &rec.voltage) {
        (Some(r), Some(v)) => format!("{} | {}", r.short_text(), v.short_text()),
        (Some(r), None) => r.short_text(),
        (None, Some(v)) => v.short_text(),
        (None, None) => String::new(),
    }
}

fn compute_layout(
    canvas: Rect,
    pkg: PackageType,
    pin_count: u32,
    compact: bool,
    body_rect: &mut Rect,
    pin1_marker: &mut Option<Pos2>,
) -> Vec<PinGeometry> {
    let mut out = Vec::with_capacity(pin_count as usize);
    let pad_margin_x = if compact { 58.0 } else { 126.0 };
    let pad_margin_y = if compact { 26.0 } else { 42.0 };

    match pkg {
        PackageType::DipSop => {
            let per_side = (pin_count.div_ceil(2)).max(1);
            let inner = canvas.shrink2(Vec2::new(pad_margin_x, pad_margin_y));
            let body_w = if compact {
                (inner.width() * 0.55).clamp(72.0, 120.0)
            } else {
                (inner.width() * 0.45).clamp(160.0, 290.0)
            };
            let max_step = if compact { 24.0 } else { 56.0 };
            let min_step = if compact { 8.0 } else { 16.0 };
            let step = (inner.height() / per_side as f32).clamp(min_step, max_step);
            let body_h = (step * per_side as f32).max(if compact { 60.0 } else { 130.0 });
            let center = canvas.center() - Vec2::new(0.0, 8.0);
            *body_rect = Rect::from_center_size(center, Vec2::new(body_w, body_h));
            *pin1_marker = Some(Pos2::new(
                body_rect.left() + (body_w * 0.12).clamp(8.0, 16.0),
                body_rect.top() + (body_h * 0.10).clamp(8.0, 16.0),
            ));

            let pad_w = if compact { 16.0 } else { 34.0 };
            let pad_h = (step * 0.72).clamp(if compact { 6.0 } else { 12.0 }, if compact { 16.0 } else { 32.0 });
            for i in 0..per_side {
                let pin = i + 1;
                let y = body_rect.top() + step * (i as f32 + 0.5);
                let pad_rect = Rect::from_center_size(
                    Pos2::new(body_rect.left() - pad_w * 0.5 - 2.0, y),
                    Vec2::new(pad_w, pad_h),
                );
                out.push(PinGeometry {
                    pin,
                    pad_rect,
                    text_pos: Pos2::new(pad_rect.left() - 5.0, y),
                    text_align: Align2::RIGHT_CENTER,
                    side: PinSide::Left,
                });
            }
            for i in 0..(pin_count - per_side) {
                let pin = per_side + i + 1;
                let row_from_top = per_side - 1 - i;
                let y = body_rect.top() + step * (row_from_top as f32 + 0.5);
                let pad_rect = Rect::from_center_size(
                    Pos2::new(body_rect.right() + pad_w * 0.5 + 2.0, y),
                    Vec2::new(pad_w, pad_h),
                );
                out.push(PinGeometry {
                    pin,
                    pad_rect,
                    text_pos: Pos2::new(pad_rect.right() + 5.0, y),
                    text_align: Align2::LEFT_CENTER,
                    side: PinSide::Right,
                });
            }
        }
        PackageType::QfpQfn => {
            let q = (pin_count / 4).max(1);
            let side_len = if compact {
                (canvas.width().min(canvas.height()) * 0.52).clamp(88.0, 130.0)
            } else {
                (canvas.width().min(canvas.height()) * 0.50).clamp(170.0, 420.0)
            };
            let center = canvas.center() - Vec2::new(0.0, 8.0);
            *body_rect = Rect::from_center_size(center, Vec2::splat(side_len));
            *pin1_marker = Some(Pos2::new(
                body_rect.left() + (side_len * 0.10).clamp(8.0, 14.0),
                body_rect.top() + (side_len * 0.10).clamp(8.0, 14.0),
            ));

            let step = side_len / q as f32;
            let thick = (step * 0.72).clamp(if compact { 5.0 } else { 10.0 }, if compact { 14.0 } else { 19.0 });
            let len = if compact { 13.0 } else { 22.0 };

            for i in 0..q {
                let pin = i + 1;
                let y = body_rect.top() + step * (i as f32 + 0.5);
                let pad_rect = Rect::from_center_size(
                    Pos2::new(body_rect.left() - len * 0.5 - 2.0, y),
                    Vec2::new(len, thick),
                );
                out.push(PinGeometry {
                    pin,
                    pad_rect,
                    text_pos: Pos2::new(pad_rect.left() - 4.0, y),
                    text_align: Align2::RIGHT_CENTER,
                    side: PinSide::Left,
                });
            }
            for i in 0..q {
                let pin = q + i + 1;
                let x = body_rect.left() + step * (i as f32 + 0.5);
                let pad_rect = Rect::from_center_size(
                    Pos2::new(x, body_rect.bottom() + len * 0.5 + 2.0),
                    Vec2::new(thick, len),
                );
                out.push(PinGeometry {
                    pin,
                    pad_rect,
                    text_pos: Pos2::new(x, pad_rect.bottom() + 4.0),
                    text_align: Align2::CENTER_TOP,
                    side: PinSide::Bottom,
                });
            }
            for i in 0..q {
                let pin = 2 * q + i + 1;
                let y = body_rect.bottom() - step * (i as f32 + 0.5);
                let pad_rect = Rect::from_center_size(
                    Pos2::new(body_rect.right() + len * 0.5 + 2.0, y),
                    Vec2::new(len, thick),
                );
                out.push(PinGeometry {
                    pin,
                    pad_rect,
                    text_pos: Pos2::new(pad_rect.right() + 4.0, y),
                    text_align: Align2::LEFT_CENTER,
                    side: PinSide::Right,
                });
            }
            for i in 0..(pin_count - 3 * q) {
                let pin = 3 * q + i + 1;
                let x = body_rect.right() - step * (i as f32 + 0.5);
                let pad_rect = Rect::from_center_size(
                    Pos2::new(x, body_rect.top() - len * 0.5 - 2.0),
                    Vec2::new(thick, len),
                );
                out.push(PinGeometry {
                    pin,
                    pad_rect,
                    text_pos: Pos2::new(x, pad_rect.top() - 4.0),
                    text_align: Align2::CENTER_BOTTOM,
                    side: PinSide::Top,
                });
            }
        }
        PackageType::SotTo => {
            let center = canvas.center() - Vec2::new(0.0, 8.0);
            if pin_count == 3 {
                let bw = if compact { 96.0 } else { 210.0 };
                let bh = if compact { 60.0 } else { 130.0 };
                *body_rect = Rect::from_center_size(center, Vec2::new(bw, bh));
                *pin1_marker = Some(Pos2::new(body_rect.left() + 14.0, body_rect.bottom() - 14.0));
                let pw = if compact { 20.0 } else { 36.0 };
                let ph = if compact { 15.0 } else { 26.0 };
                let dx = if compact { 22.0 } else { 46.0 };
                let dy = if compact { 11.0 } else { 20.0 };
                let positions = [
                    (1, Pos2::new(body_rect.left() + dx, body_rect.bottom() + dy), PinSide::Bottom),
                    (2, Pos2::new(body_rect.right() - dx, body_rect.bottom() + dy), PinSide::Bottom),
                    (3, Pos2::new(body_rect.center().x, body_rect.top() - dy), PinSide::Top),
                ];
                for (pin, pos, side) in positions {
                    let pad_rect = Rect::from_center_size(pos, Vec2::new(pw, ph));
                    let (text_pos, text_align) = match side {
                        PinSide::Bottom => (Pos2::new(pos.x, pad_rect.bottom() + 5.0), Align2::CENTER_TOP),
                        _ => (Pos2::new(pos.x, pad_rect.top() - 5.0), Align2::CENTER_BOTTOM),
                    };
                    out.push(PinGeometry {
                        pin,
                        pad_rect,
                        text_pos,
                        text_align,
                        side,
                    });
                }
            } else {
                return compute_layout(canvas, PackageType::DipSop, pin_count, compact, body_rect, pin1_marker);
            }
        }
        PackageType::SingleRow => {
            let inner = canvas.shrink2(Vec2::new(if compact { 18.0 } else { 26.0 }, 34.0));
            let min_cell_w = if compact { 36.0 } else { 115.0 };
            let cols = ((inner.width() / min_cell_w).floor() as u32).clamp(1, pin_count.max(1));
            let cell_w = (inner.width() / cols as f32).min(if compact { 44.0 } else { 135.0 });
            let rows = pin_count.div_ceil(cols);
            let cell_h = (inner.height() / rows as f32).clamp(24.0, 56.0);
            let pad_sz = if compact { Vec2::new(18.0, 16.0) } else { Vec2::new(26.0, 22.0) };
            for idx in 0..pin_count {
                let r = idx / cols;
                let c = idx % cols;
                let x = inner.left() + c as f32 * cell_w + pad_sz.x * 0.7;
                let y = inner.top() + r as f32 * cell_h + cell_h * 0.5;
                let pad_rect = Rect::from_center_size(Pos2::new(x, y), pad_sz);
                out.push(PinGeometry {
                    pin: idx + 1,
                    pad_rect,
                    text_pos: if compact {
                        Pos2::new(pad_rect.center().x, pad_rect.bottom() + 2.0)
                    } else {
                        Pos2::new(pad_rect.right() + 6.0, y)
                    },
                    text_align: if compact { Align2::CENTER_TOP } else { Align2::LEFT_CENTER },
                    side: PinSide::Inline,
                });
            }
        }
    }

    out
}

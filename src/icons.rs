// Original vector icons for Speed Download Manager (drawn in code, no external art).
use eframe::egui::{pos2, vec2, Color32, Painter, Pos2, Rect, Shape, Stroke};

#[derive(Clone, Copy)]
pub enum Icon {
    Add,
    Resume,
    Stop,
    StopAll,
    Delete,
    DeleteDone,
    Options,
    Scheduler,
    StartQueue,
    StopQueue,
    Browser,
}

fn base_color(i: Icon) -> Color32 {
    match i {
        Icon::Add => Color32::from_rgb(14, 140, 220),
        Icon::Resume => Color32::from_rgb(46, 160, 67),
        Icon::Stop => Color32::from_rgb(240, 140, 0),
        Icon::StopAll => Color32::from_rgb(220, 110, 0),
        Icon::Delete => Color32::from_rgb(214, 58, 58),
        Icon::DeleteDone => Color32::from_rgb(170, 70, 160),
        Icon::Options => Color32::from_rgb(96, 110, 130),
        Icon::Scheduler => Color32::from_rgb(0, 150, 136),
        Icon::StartQueue => Color32::from_rgb(63, 81, 181),
        Icon::StopQueue => Color32::from_rgb(121, 85, 72),
        Icon::Browser => Color32::from_rgb(3, 155, 229),
    }
}

fn gray(c: Color32) -> Color32 {
    let l = ((c.r() as u32 + c.g() as u32 + c.b() as u32) / 3) as u8;
    Color32::from_rgb(l / 2 + 100, l / 2 + 100, l / 2 + 100)
}

pub fn draw(p: &Painter, r: Rect, icon: Icon, enabled: bool) {
    let mut col = base_color(icon);
    if !enabled {
        col = gray(col);
    }
    let c = r.center();
    let s = r.width() / 2.0;
    // soft shadow + badge
    p.circle_filled(c + vec2(0.0, 1.5), s, Color32::from_black_alpha(40));
    p.circle_filled(c, s, col);
    p.circle_stroke(c, s - 1.5, Stroke::new(1.0_f32, Color32::from_white_alpha(60)));
    let w = Color32::WHITE;
    let st = Stroke::new(s * 0.18, w);
    let at = |x: f32, y: f32| -> Pos2 { pos2(c.x + x * s, c.y + y * s) };
    match icon {
        Icon::Add => {
            p.line_segment([at(-0.5, 0.0), at(0.5, 0.0)], st);
            p.line_segment([at(0.0, -0.5), at(0.0, 0.5)], st);
        }
        Icon::Resume => {
            p.add(Shape::convex_polygon(
                vec![at(-0.3, -0.48), at(0.5, 0.0), at(-0.3, 0.48)],
                w,
                Stroke::NONE,
            ));
        }
        Icon::Stop => {
            p.rect_filled(Rect::from_center_size(c, vec2(s * 0.85, s * 0.85)), 2.0, w);
        }
        Icon::StopAll => {
            p.rect_filled(Rect::from_min_size(at(-0.55, -0.55), vec2(s * 0.7, s * 0.7)), 2.0, Color32::from_white_alpha(150));
            p.rect_filled(Rect::from_min_size(at(-0.2, -0.2), vec2(s * 0.75, s * 0.75)), 2.0, w);
        }
        Icon::Delete => {
            p.line_segment([at(-0.4, -0.4), at(0.4, 0.4)], st);
            p.line_segment([at(0.4, -0.4), at(-0.4, 0.4)], st);
        }
        Icon::DeleteDone => {
            let t = Stroke::new(s * 0.16, w);
            p.line_segment([at(-0.55, -0.05), at(-0.25, 0.3)], t);
            p.line_segment([at(-0.25, 0.3), at(0.25, -0.35)], t);
            p.line_segment([at(0.15, 0.35), at(0.55, 0.35)], t);
        }
        Icon::Options => {
            let t = Stroke::new(s * 0.2, w);
            for k in 0..8 {
                let a = k as f32 * std::f32::consts::PI / 4.0;
                let (sn, cs) = a.sin_cos();
                p.line_segment([at(cs * 0.3, sn * 0.3), at(cs * 0.58, sn * 0.58)], t);
            }
            p.circle_filled(c, s * 0.38, w);
            p.circle_filled(c, s * 0.16, col);
        }
        Icon::Scheduler => {
            p.circle_stroke(c, s * 0.55, Stroke::new(s * 0.12, w));
            let t = Stroke::new(s * 0.12, w);
            p.line_segment([c, at(0.0, -0.38)], t);
            p.line_segment([c, at(0.28, 0.12)], t);
        }
        Icon::StartQueue | Icon::StopQueue => {
            let t = Stroke::new(s * 0.12, w);
            for (i, y) in [-0.4f32, -0.1, 0.2].iter().enumerate() {
                let x1 = if i == 2 { -0.05 } else { 0.5 };
                p.line_segment([at(-0.55, *y), at(x1, *y)], t);
            }
            if let Icon::StartQueue = icon {
                p.add(Shape::convex_polygon(vec![at(0.1, 0.1), at(0.55, 0.35), at(0.1, 0.6)], w, Stroke::NONE));
            } else {
                p.rect_filled(Rect::from_min_size(at(0.1, 0.12), vec2(s * 0.45, s * 0.45)), 1.0, w);
            }
        }
        Icon::Browser => {
            let t = Stroke::new(s * 0.1, w);
            p.circle_stroke(c, s * 0.55, t);
            p.line_segment([at(-0.55, 0.0), at(0.55, 0.0)], t);
            p.line_segment([at(0.0, -0.55), at(0.0, 0.55)], t);
            // meridian
            let pts: Vec<Pos2> = (0..=16)
                .map(|k| {
                    let a = -std::f32::consts::FRAC_PI_2 + k as f32 * std::f32::consts::PI / 16.0;
                    at(a.cos() * 0.28, a.sin() * 0.55)
                })
                .collect();
            p.add(Shape::line(pts.clone(), t));
            let pts2: Vec<Pos2> = pts.iter().map(|q| pos2(2.0 * c.x - q.x, q.y)).collect();
            p.add(Shape::line(pts2, t));
        }
    }
}

/// Small category glyph used in the list and the tree
pub fn category_color(cat: crate::settings::Category) -> Color32 {
    use crate::settings::Category::*;
    match cat {
        Compressed => Color32::from_rgb(230, 160, 30),
        Documents => Color32::from_rgb(30, 120, 220),
        Music => Color32::from_rgb(150, 70, 200),
        Video => Color32::from_rgb(220, 60, 60),
        Programs => Color32::from_rgb(40, 160, 80),
        Other => Color32::from_rgb(120, 130, 140),
    }
}

pub fn file_glyph(p: &Painter, r: Rect, col: Color32) {
    // a little page with folded corner
    let w = r.width();
    let x0 = r.left() + w * 0.15;
    let x1 = r.right() - w * 0.15;
    let y0 = r.top() + 1.0;
    let y1 = r.bottom() - 1.0;
    let f = w * 0.28;
    let body = vec![pos2(x0, y0), pos2(x1 - f, y0), pos2(x1, y0 + f), pos2(x1, y1), pos2(x0, y1)];
    p.add(Shape::convex_polygon(body, col, Stroke::NONE));
    p.add(Shape::convex_polygon(
        vec![pos2(x1 - f, y0), pos2(x1, y0 + f), pos2(x1 - f, y0 + f)],
        Color32::from_white_alpha(140),
        Stroke::NONE,
    ));
}

pub fn folder_glyph(p: &Painter, r: Rect, col: Color32) {
    let tab = Rect::from_min_size(r.left_top() + vec2(1.0, 2.0), vec2(r.width() * 0.45, r.height() * 0.3));
    p.rect_filled(tab, 1.5, col);
    let body = Rect::from_min_max(r.left_top() + vec2(1.0, r.height() * 0.25), r.right_bottom() - vec2(1.0, 1.0));
    p.rect_filled(body, 2.0, col);
}

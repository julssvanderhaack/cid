//! Los botones de la ventana (minimizar, maximizar o restaurar, cerrar) al
//! final de la barra de arriba, en el estilo elegido en Ajustes → Apariencia: los de Windows 11, los de Windows
//! clásico (inspirados en los de XP, con los colores del tema), el semáforo de
//! macOS, los círculos de GNOME, sus signos solos y con el ratón encima en una
//! caja de color («GNOME en caja», el de serie) o los de KDE (Breeze). Y
//! los de antes de Cid: el suyo (un fondo redondeado), el azul de Windows XP y
//! el de Omarchy (planos, con el borde de la ventana activa de Hyprland).

use crate::i18n::tr;
use crate::theme::{alpha, ink_on, mix, rgb, Theme};
use egui::{pos2, vec2, Color32, Id, Painter, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Style {
    Windows,
    Classic,
    MacOs,
    Gnome,
    GnomeBox,
    Kde,
    Cid,
    WinXp,
    Omarchy,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Position {
    Left,
    Right,
    Hidden,
}

impl Position {
    pub fn from_key(key: &str) -> Self {
        match key {
            "left" => Self::Left,
            "hidden" => Self::Hidden,
            _ => Self::Right,
        }
    }

    fn left(self, bar: Rect, style: Style) -> Option<f32> {
        let (cell, margin) = style.cell();
        match self {
            Self::Left => Some(bar.left() + margin),
            Self::Right => Some(bar.right() - margin - 3.0 * cell),
            Self::Hidden => None,
        }
    }
}

/// Cada estilo, su clave en settings.toml y su nombre.
pub const STYLES: [(Style, &str, &str); 9] = [
    (Style::GnomeBox, "gnome_caja", "GNOME en caja"),
    (Style::Cid, "cid", "Cid"),
    (Style::Windows, "windows", "Windows"),
    (Style::Classic, "classic", "Windows clásico"),
    (Style::MacOs, "macos", "macOS"),
    (Style::WinXp, "winxp", "Windows XP"),
    (Style::Gnome, "gnome", "GNOME"),
    (Style::Kde, "kde", "KDE"),
    (Style::Omarchy, "omarchy", "Omarchy"),
];

/// Las claves de antes (el ajuste `win_buttons` de la 0.6) con su estilo de ahora.
pub fn from_old_key(key: &str) -> &'static str {
    match key {
        "win11" => "windows",
        "cid" | "gnome" | "kde" | "winxp" | "omarchy" => STYLES.iter().find(|(_, k, _)| *k == key).map(|x| x.1).unwrap_or("gnome_caja"),
        _ => "gnome_caja",
    }
}

impl Style {
    /// El de esa clave; con una que no es ninguna, el de serie.
    pub fn from_key(key: &str) -> Style {
        STYLES.iter().find(|(_, k, _)| *k == key).map(|(s, _, _)| *s).unwrap_or(Style::GnomeBox)
    }

    pub fn index(self) -> usize {
        STYLES.iter().position(|(s, _, _)| *s == self).unwrap_or(0)
    }

    pub fn name(self) -> &'static str {
        STYLES[self.index()].2
    }

    /// El ancho de la celda de cada botón (su sitio para el clic, del alto de
    /// la barra) y lo que queda libre al final de la barra.
    fn cell(self) -> (f32, f32) {
        match self {
            Style::Windows => (40.0, 0.0),
            Style::Classic => (23.0, 6.0),
            Style::MacOs => (20.0, 10.0),
            Style::Gnome => (34.0, 4.0),
            Style::GnomeBox => (30.0, 2.0),
            Style::Kde => (28.0, 4.0),
            Style::Cid => (34.0, 4.0),
            Style::WinXp => (24.0, 6.0),
            Style::Omarchy => (32.0, 6.0),
        }
    }

    /// De izquierda a derecha: en macOS cerrar, minimizar y maximizar; en los
    /// demás minimizar, maximizar y cerrar.
    fn order(self) -> [Btn; 3] {
        if self == Style::MacOs {
            [Btn::Close, Btn::Minimize, Btn::Maximize]
        } else {
            [Btn::Minimize, Btn::Maximize, Btn::Close]
        }
    }

    /// Lo que ocupan los tres, con su margen.
    pub fn width(self) -> f32 {
        let (cell, margin) = self.cell();
        3.0 * cell + margin
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Btn {
    Minimize,
    Maximize,
    Close,
}

/// Coloca los tres botones en la barra y devuelve el que se ha pulsado.
pub fn window_buttons(ui: &mut Ui, bar: Rect, style: Style, position: Position, t: &Theme, maximized: bool) -> Option<Btn> {
    let (cell, _) = style.cell();
    let Some(left) = position.left(bar, style) else {
        return None;
    };
    let cells: Vec<(Btn, Rect, egui::Response)> = style
        .order()
        .into_iter()
        .enumerate()
        .map(|(i, b)| {
            let r = Rect::from_min_size(pos2(left + i as f32 * cell, bar.top()), vec2(cell, bar.height()));
            let resp = ui.interact(r, Id::unique(("winbtn", b as u8)), Sense::click());
            (b, r, resp)
        })
        .collect();
    let group = cells.iter().any(|(_, _, r)| r.hovered());
    let mut clicked = None;
    for (b, r, resp) in cells {
        draw(ui.painter(), style, t, r, b, resp.hovered(), group, maximized);
        if resp.clicked() {
            clicked = Some(b);
        }
        resp.on_hover_text(tr(match b {
            Btn::Minimize => "Minimizar",
            Btn::Maximize if maximized => "Restaurar",
            Btn::Maximize => "Maximizar",
            Btn::Close => "Cerrar la ventana",
        }));
    }
    clicked
}

/// Una muestra de los tres (en Ajustes): como se ven sin el ratón encima.
pub fn preview(p: &Painter, bar: Rect, style: Style, t: &Theme) {
    let (cell, _) = style.cell();
    for (i, b) in style.order().into_iter().enumerate() {
        let r = Rect::from_min_size(pos2(bar.left() + i as f32 * cell, bar.top()), vec2(cell, bar.height()));
        draw(p, style, t, r, b, false, style == Style::MacOs, false);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw(p: &Painter, style: Style, t: &Theme, rect: Rect, b: Btn, hover: bool, group: bool, maximized: bool) {
    match style {
        Style::Windows => draw_windows(p, t, rect, b, hover, maximized),
        Style::Classic => draw_classic(p, t, rect, b, hover, maximized),
        Style::MacOs => draw_macos(p, rect, b, group, maximized),
        Style::Gnome => {
            let c = rect.center();
            p.circle_filled(c, 12.0, alpha(t.fg, if hover { 56.0 / 255.0 } else { 28.0 / 255.0 }));
            gnome_sign(p, c, b, maximized, t.fg);
        }
        Style::GnomeBox => draw_gnome_box(p, t, rect, b, hover, maximized),
        Style::Kde => draw_kde(p, t, rect, b, hover, maximized),
        Style::Cid => {
            // Un fondo redondeado al pasar, rojo en cerrar.
            let r = Rect::from_center_size(rect.center(), vec2(rect.width() - 4.0, (rect.height() - 8.0).min(28.0)));
            let close = b == Btn::Close;
            if hover {
                p.rect_filled(r, 6.0f32.min(r.height() * 0.5), if close { t.red } else { t.raised });
            }
            let fg = if hover && close { Color32::WHITE } else { t.fg };
            glyph(p, b, maximized, r.center(), 10.0, Stroke::new(1.5, fg));
        }
        Style::WinXp => draw_winxp(p, rect, b, hover, maximized),
        Style::Omarchy => {
            // Planos y de esquinas rectas; al pasar, el borde del acento (rojo en cerrar).
            let r = Rect::from_center_size(rect.center(), vec2(rect.width() - 4.0, (rect.height() - 8.0).min(28.0)));
            let col = if b == Btn::Close { t.red } else { t.accent };
            if hover {
                p.rect_stroke(r, 0.0, Stroke::new(2.0, col), StrokeKind::Inside);
            }
            glyph(p, b, maximized, r.center(), (r.height() * 0.32).round(), Stroke::new(1.6, if hover { col } else { t.muted }));
        }
    }
}

/// El signo de cada botón (de los estilos de antes), centrado en `c` y de lado `d`.
fn glyph(p: &Painter, b: Btn, maximized: bool, c: Pos2, d: f32, s: Stroke) {
    let at = |x: f32, y: f32| pos2(c.x + x * d * 0.5, c.y + y * d * 0.5);
    match b {
        Btn::Close => {
            p.line_segment([at(-1.0, -1.0), at(1.0, 1.0)], s);
            p.line_segment([at(-1.0, 1.0), at(1.0, -1.0)], s);
        }
        Btn::Minimize => {
            p.line_segment([at(-1.0, 0.0), at(1.0, 0.0)], s);
        }
        Btn::Maximize if maximized => {
            p.rect_stroke(Rect::from_min_max(at(-1.0, -0.5), at(0.5, 1.0)), 1.0, s, StrokeKind::Middle);
            p.line(vec![at(-0.5, -0.5), at(-0.5, -1.0), at(1.0, -1.0), at(1.0, 0.5), at(0.5, 0.5)], s);
        }
        Btn::Maximize => {
            p.rect_stroke(Rect::from_min_max(at(-1.0, -1.0), at(1.0, 1.0)), 1.0, s, StrokeKind::Middle);
        }
    }
}

/// Un degradado de arriba abajo.
fn gradient(p: &Painter, r: Rect, top: Color32, bottom: Color32) {
    let mut m = egui::Mesh::default();
    m.colored_vertex(r.left_top(), top);
    m.colored_vertex(r.right_top(), top);
    m.colored_vertex(r.left_bottom(), bottom);
    m.colored_vertex(r.right_bottom(), bottom);
    m.add_triangle(0, 1, 2);
    m.add_triangle(1, 2, 3);
    p.add(Shape::mesh(m));
}

/// Windows XP: cuadrados azules redondeados con brillo y borde blanco; cerrar, rojo anaranjado.
fn draw_winxp(p: &Painter, rect: Rect, b: Btn, hover: bool, maximized: bool) {
    let r = Rect::from_center_size(rect.center(), vec2(21.0, 21.0));
    let c = r.center();
    let (top, mid, bottom) = if b == Btn::Close {
        (rgb(0xf0a085), rgb(0xe05a32), rgb(0xc23512))
    } else {
        (rgb(0x8cb8ff), rgb(0x3d7df0), rgb(0x1f52d6))
    };
    let lift = |col: Color32| if hover { mix(col, Color32::WHITE, 0.18) } else { col };
    p.rect_filled(r, 3.0, lift(mid));
    let inner = r.shrink(1.5);
    let half = pos2(inner.right(), inner.top() + inner.height() * 0.45);
    gradient(p, Rect::from_min_max(inner.left_top(), half), lift(top), lift(mid));
    gradient(p, Rect::from_min_max(pos2(inner.left(), half.y), inner.right_bottom()), lift(mid), lift(bottom));
    p.rect_stroke(r, 3.0, Stroke::new(1.0, Color32::WHITE), StrokeKind::Inside);
    let d = (r.width() * 0.42).round();
    let w = Color32::WHITE;
    let at = |x: f32, y: f32| pos2(c.x + x * d * 0.5, c.y + y * d * 0.5);
    match b {
        Btn::Minimize => {
            p.line_segment([at(-0.8, 0.75), at(0.1, 0.75)], Stroke::new(2.6, w));
        }
        Btn::Maximize if maximized => {
            p.rect_stroke(Rect::from_min_max(at(-0.9, -0.2), at(0.4, 0.95)), 0.0, Stroke::new(1.2, w), StrokeKind::Middle);
            p.line_segment([at(-0.9, -0.1), at(0.4, -0.1)], Stroke::new(2.0, w));
            p.line(vec![at(-0.4, -0.2), at(-0.4, -0.9), at(0.95, -0.9), at(0.95, 0.35), at(0.4, 0.35)], Stroke::new(1.2, w));
        }
        Btn::Maximize => {
            p.rect_stroke(Rect::from_min_max(at(-0.9, -0.9), at(0.9, 0.9)), 0.0, Stroke::new(1.2, w), StrokeKind::Middle);
            p.line_segment([at(-0.9, -0.75), at(0.9, -0.75)], Stroke::new(2.4, w));
        }
        Btn::Close => glyph(p, b, false, c, d * 0.9, Stroke::new(2.2, w)),
    }
}

fn line(p: &Painter, a: Pos2, b: Pos2, w: f32, color: Color32) {
    p.line_segment([a, b], Stroke::new(w, color));
}

fn stroke_rect(p: &Painter, x: f32, y: f32, w: f32, h: f32, radius: f32, width: f32, color: Color32) {
    p.rect_stroke(Rect::from_min_size(pos2(x, y), vec2(w, h)), radius, Stroke::new(width, color), StrokeKind::Middle);
}

fn fill_rect(p: &Painter, x: f32, y: f32, w: f32, h: f32, color: Color32) {
    p.rect_filled(Rect::from_min_size(pos2(x, y), vec2(w, h)), 0.0, color);
}

/// Windows 11: el signo fino en el centro de su hueco y, con el ratón encima,
/// el hueco entero relleno (sin tapar la línea de debajo de la barra): el de
/// cerrar en rojo, los otros dos en el color de lo que se levanta.
fn draw_windows(p: &Painter, t: &Theme, rect: Rect, b: Btn, hover: bool, maximized: bool) {
    if hover {
        let cell = Rect::from_min_max(rect.min, pos2(rect.right(), rect.bottom() - 1.0));
        p.rect_filled(cell, 0.0, if b == Btn::Close { t.red } else { t.raised });
    }
    let color = if hover && b == Btn::Close { t.on_accent } else { t.fg };
    let (cx, cy) = (rect.center().x, rect.center().y);
    match b {
        Btn::Minimize => line(p, pos2(cx - 5.0, cy), pos2(cx + 5.0, cy), 1.2, color),
        Btn::Maximize if maximized => {
            stroke_rect(p, cx - 5.0, cy - 3.0, 8.0, 8.0, 1.0, 1.2, color);
            line(p, pos2(cx - 3.0, cy - 5.0), pos2(cx + 5.0, cy - 5.0), 1.2, color);
            line(p, pos2(cx + 5.0, cy - 5.0), pos2(cx + 5.0, cy + 3.0), 1.2, color);
        }
        Btn::Maximize => stroke_rect(p, cx - 5.0, cy - 5.0, 10.0, 10.0, 1.0, 1.2, color),
        Btn::Close => {
            line(p, pos2(cx - 5.0, cy - 5.0), pos2(cx + 5.0, cy + 5.0), 1.2, color);
            line(p, pos2(cx + 5.0, cy - 5.0), pos2(cx - 5.0, cy + 5.0), 1.2, color);
        }
    }
}

/// Una ventanita de los signos de Windows clásico: su contorno y su barra de
/// título gruesa arriba.
fn classic_window(p: &Painter, x: f32, y: f32, w: f32, h: f32, color: Color32) {
    stroke_rect(p, x, y, w, h, 0.0, 1.2, color);
    fill_rect(p, x - 0.6, y - 0.6, w + 1.2, 2.6, color);
}

/// Windows clásico, inspirado en los de Windows XP, con los colores del tema:
/// un cuadrado redondeado del color de estos botones en el tema (sin uno
/// propio, su acento; CWP lleva el gris claro de las ventanas de Windows) y el
/// de cerrar del rojo del tema; con un degradado de arriba abajo, un borde más
/// claro y signos gruesos que se leen sobre él; más claro con el ratón encima.
fn draw_classic(p: &Painter, t: &Theme, rect: Rect, b: Btn, hover: bool, maximized: bool) {
    const SIDE: f32 = 21.0;
    const BANDS: usize = 12;
    let mut base = if b == Btn::Close { t.red } else { t.classic.unwrap_or(t.accent) };
    if hover {
        base = mix(base, Color32::WHITE, 0.18);
    }
    let shades = [mix(base, Color32::WHITE, 0.35), base, mix(base, Color32::BLACK, 0.22)];
    let bx = Rect::from_center_size(rect.center(), vec2(SIDE, SIDE));
    // El degradado: bandas del cuadrado, cada una de su color.
    for i in 0..BANDS {
        let top = bx.top() + bx.height() * i as f32 / BANDS as f32;
        let bottom = bx.top() + bx.height() * (i + 1) as f32 / BANDS as f32;
        let amount = (i as f32 + 0.5) / BANDS as f32;
        let color = if amount < 0.5 { mix(shades[0], shades[1], amount * 2.0) } else { mix(shades[1], shades[2], (amount - 0.5) * 2.0) };
        let band = Rect::from_min_max(pos2(bx.left() - 1.0, top), pos2(bx.right() + 1.0, bottom)).intersect(p.clip_rect());
        p.with_clip_rect(band).rect_filled(bx, 3.0, color);
    }
    p.rect_stroke(bx, 3.0, Stroke::new(1.0, mix(base, Color32::WHITE, 0.6)), StrokeKind::Middle);
    let sign = ink_on(base);
    let (x, y) = (bx.left(), bx.top());
    match b {
        Btn::Minimize => fill_rect(p, x + 5.5, y + 13.5, 7.0, 2.6, sign),
        Btn::Maximize if maximized => {
            // Restaurar: la ventana de detrás, solo lo que deja ver la de delante.
            fill_rect(p, x + 7.4, y + 4.4, 9.2, 2.6, sign);
            line(p, pos2(x + 16.0, y + 5.0), pos2(x + 16.0, y + 12.0), 1.2, sign);
            line(p, pos2(x + 13.0, y + 12.0), pos2(x + 16.6, y + 12.0), 1.2, sign);
            line(p, pos2(x + 8.0, y + 5.0), pos2(x + 8.0, y + 8.0), 1.2, sign);
            classic_window(p, x + 4.5, y + 8.5, 8.5, 7.5, sign);
        }
        Btn::Maximize => classic_window(p, x + 5.0, y + 5.0, 11.0, 11.0, sign),
        Btn::Close => {
            line(p, pos2(x + 6.0, y + 6.0), pos2(x + 15.0, y + 15.0), 2.4, sign);
            line(p, pos2(x + 15.0, y + 6.0), pos2(x + 6.0, y + 15.0), 2.4, sign);
        }
    }
}

/// macOS: el semáforo, tres círculos (cerrar rojo, minimizar amarillo,
/// maximizar verde) con sus signos solo con el ratón sobre cualquiera de ellos:
/// ×, − y los dos triángulos de ampliar (hacia dentro si ya está maximizada).
fn draw_macos(p: &Painter, rect: Rect, b: Btn, signs: bool, maximized: bool) {
    const FILL: [u32; 3] = [0xFF5F57, 0xFEBC2E, 0x28C840];
    const EDGE: [u32; 3] = [0xE2463F, 0xE1A116, 0x1AAB29];
    const SIGN: [u32; 3] = [0x8C1A10, 0x9A5A00, 0x0B6518];
    let light = match b {
        Btn::Close => 0,
        Btn::Minimize => 1,
        Btn::Maximize => 2,
    };
    let c = rect.center();
    let (cx, cy) = (c.x, c.y);
    p.circle_filled(c, 6.0, rgb(FILL[light]));
    p.circle_stroke(c, 6.0, Stroke::new(0.7, rgb(EDGE[light])));
    if !signs {
        return;
    }
    let sign = rgb(SIGN[light]);
    let tri = |pts: [Pos2; 3]| {
        p.add(Shape::convex_polygon(pts.to_vec(), sign, Stroke::NONE));
    };
    match b {
        Btn::Close => {
            line(p, pos2(cx - 2.8, cy - 2.8), pos2(cx + 2.8, cy + 2.8), 1.3, sign);
            line(p, pos2(cx + 2.8, cy - 2.8), pos2(cx - 2.8, cy + 2.8), 1.3, sign);
        }
        Btn::Minimize => line(p, pos2(cx - 3.6, cy), pos2(cx + 3.6, cy), 1.4, sign),
        Btn::Maximize if maximized => {
            tri([pos2(cx - 1.0, cy - 1.0), pos2(cx - 4.4, cy - 1.0), pos2(cx - 1.0, cy - 4.4)]);
            tri([pos2(cx + 1.0, cy + 1.0), pos2(cx + 4.4, cy + 1.0), pos2(cx + 1.0, cy + 4.4)]);
        }
        Btn::Maximize => {
            tri([pos2(cx - 3.4, cy - 3.4), pos2(cx + 0.2, cy - 3.4), pos2(cx - 3.4, cy + 0.2)]);
            tri([pos2(cx + 3.4, cy + 3.4), pos2(cx - 0.2, cy + 3.4), pos2(cx + 3.4, cy - 0.2)]);
        }
    }
}

/// El signo de un botón de GNOME (Adwaita), fino: − abajo, un cuadrado (o
/// dos, restaurar) y ×.
fn gnome_sign(p: &Painter, c: Pos2, b: Btn, maximized: bool, color: Color32) {
    let (cx, cy) = (c.x, c.y);
    match b {
        Btn::Minimize => line(p, pos2(cx - 4.0, cy + 3.0), pos2(cx + 4.0, cy + 3.0), 1.5, color),
        Btn::Maximize if maximized => {
            stroke_rect(p, cx - 4.5, cy - 2.0, 6.5, 6.5, 1.2, 1.4, color);
            p.line(vec![pos2(cx - 2.0, cy - 4.5), pos2(cx + 4.5, cy - 4.5), pos2(cx + 4.5, cy + 2.0)], Stroke::new(1.4, color));
        }
        Btn::Maximize => stroke_rect(p, cx - 4.0, cy - 4.0, 8.0, 8.0, 0.8, 1.5, color),
        Btn::Close => {
            line(p, pos2(cx - 3.6, cy - 3.6), pos2(cx + 3.6, cy + 3.6), 1.5, color);
            line(p, pos2(cx + 3.6, cy - 3.6), pos2(cx - 3.6, cy + 3.6), 1.5, color);
        }
    }
}

/// GNOME en caja: los signos de GNOME solos y, con el ratón encima, en una
/// caja cuadrada de esquinas redondeadas: la de cerrar roja, la de maximizar
/// amarilla, la de restaurar naranja (entre su rojo y su amarillo) y la de
/// minimizar celeste (su cian brillante). El signo, en lo que se lee sobre ella.
fn draw_gnome_box(p: &Painter, t: &Theme, rect: Rect, b: Btn, hover: bool, maximized: bool) {
    let c = rect.center();
    let mut sign = t.fg;
    if hover {
        let fill = match b {
            Btn::Close => t.red,
            Btn::Maximize if maximized => mix(t.red, t.ansi[3], 0.5),
            Btn::Maximize => t.ansi[3],
            Btn::Minimize => t.ansi[14],
        };
        let side = rect.height() - 8.0;
        let bx = Rect::from_min_size(pos2(c.x - side * 0.5, rect.top() + 4.0), vec2(side, side));
        p.rect_filled(bx, 4.0, fill);
        sign = ink_on(fill);
    }
    gnome_sign(p, c, b, maximized, sign);
}

/// KDE (Breeze): solo el signo, ˅ minimizar, ˄ maximizar, un rombo restaurar
/// y ×; con el ratón encima, un círculo del color del texto con el signo del
/// de la barra (el de cerrar, rojo con el signo blanco).
fn draw_kde(p: &Painter, t: &Theme, rect: Rect, b: Btn, hover: bool, maximized: bool) {
    let c = rect.center();
    let (cx, cy) = (c.x, c.y);
    let mut color = t.fg;
    if hover {
        p.circle_filled(c, 10.0, if b == Btn::Close { t.red } else { t.fg });
        color = if b == Btn::Close { Color32::WHITE } else { t.surface };
    }
    let s = Stroke::new(1.5, color);
    match b {
        Btn::Minimize => {
            p.line(vec![pos2(cx - 4.0, cy - 2.0), pos2(cx, cy + 2.0), pos2(cx + 4.0, cy - 2.0)], s);
        }
        Btn::Maximize if maximized => {
            p.add(Shape::closed_line(vec![pos2(cx, cy - 4.5), pos2(cx + 4.5, cy), pos2(cx, cy + 4.5), pos2(cx - 4.5, cy)], s));
        }
        Btn::Maximize => {
            p.line(vec![pos2(cx - 4.0, cy + 2.0), pos2(cx, cy - 2.0), pos2(cx + 4.0, cy + 2.0)], s);
        }
        Btn::Close => {
            line(p, pos2(cx - 4.0, cy - 4.0), pos2(cx + 4.0, cy + 4.0), 1.5, color);
            line(p, pos2(cx + 4.0, cy - 4.0), pos2(cx - 4.0, cy + 4.0), 1.5, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estilos() {
        // Las claves; una desconocida, el de serie.
        assert_eq!(Style::from_key("classic"), Style::Classic);
        assert_eq!(Style::from_key("gnome_caja"), Style::GnomeBox);
        assert_eq!(Style::from_key("otra"), Style::GnomeBox);
        assert_eq!(Position::from_key("left"), Position::Left);
        assert_eq!(Position::from_key("hidden"), Position::Hidden);
        assert_eq!(Position::from_key("otra"), Position::Right);
        for (s, key, _) in STYLES {
            assert_eq!(Style::from_key(key), s);
            assert_eq!(STYLES[s.index()].1, key);
        }
        // Las de la 0.6 pasan a las de ahora.
        assert_eq!(from_old_key("win11"), "windows");
        assert_eq!(from_old_key("winxp"), "winxp");
        assert_eq!(from_old_key("omarchy"), "omarchy");
        assert_eq!(from_old_key("rara"), "gnome_caja");
        // macOS: cerrar, minimizar, maximizar.
        assert_eq!(Style::MacOs.order(), [Btn::Close, Btn::Minimize, Btn::Maximize]);
        assert_eq!(Style::Windows.width(), 120.0);
        let bar = Rect::from_min_max(pos2(10.0, 0.0), pos2(510.0, 32.0));
        assert_eq!(Position::Left.left(bar, Style::Windows), Some(10.0));
        assert_eq!(Position::Right.left(bar, Style::Windows), Some(390.0));
        assert_eq!(Position::Hidden.left(bar, Style::Windows), None);
    }
}

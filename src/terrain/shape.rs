//! Forma do mundo: disco, quadrado, retângulo, elipse ou polígono com
//! arredondamento. A distância normalizada (1 na borda) alimenta a máscara de
//! continente do mesmo jeito que o disco de sempre.

use super::Params;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
/// Forma do contorno do mundo.
pub enum Shape {
    /// Disco (o padrão).
    Disk,
    /// Quadrado.
    Square,
    /// Retângulo (usa `aspect`).
    Rect,
    /// Elipse (usa `aspect`).
    Ellipse,
    /// Polígono regular arredondado (usa `sides` e `round`).
    Polygon,
}

impl Shape {
    /// Lê a forma pelo nome (português ou inglês); `None` se desconhecida.
    pub fn parse(s: &str) -> Option<Shape> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "disco" | "disk" | "circulo" | "círculo" => Shape::Disk,
            "quadrado" | "square" | "quad" => Shape::Square,
            "retangulo" | "retângulo" | "rect" => Shape::Rect,
            "elipse" | "ellipse" => Shape::Ellipse,
            "poligono" | "polígono" | "polygon" => Shape::Polygon,
            _ => return None,
        })
    }

    /// Nome canônico em português.
    pub fn name(self) -> &'static str {
        match self {
            Shape::Disk => "disco",
            Shape::Square => "quadrado",
            Shape::Rect => "retangulo",
            Shape::Ellipse => "elipse",
            Shape::Polygon => "poligono",
        }
    }

    /// Código numérico estável (entra na chave do cache e na ABI).
    pub fn code(self) -> u32 {
        self as u32
    }

    /// Reconstrói a forma a partir do código (desconhecido vira disco).
    pub fn from_code(c: u32) -> Shape {
        match c {
            1 => Shape::Square,
            2 => Shape::Rect,
            3 => Shape::Ellipse,
            4 => Shape::Polygon,
            _ => Shape::Disk,
        }
    }
}

/// Distância normalizada ao centro: 1 na borda da forma, 0 no centro, >1 fora.
///
/// `aspect` é largura/altura (para retângulo, elipse e polígono), `sides` é o
/// número de lados do polígono e `round` (0..1) mistura o polígono com um
/// círculo, arredondando os cantos.
pub fn distance(cx: f32, cy: f32, shape: Shape, aspect: f32, sides: u32, round: f32) -> f32 {
    // semi-eixos dentro do domínio (meio lado = 0,5): a maior dimensão ocupa tudo
    let a = aspect.clamp(0.2, 5.0);
    let (ax, ay) = if a >= 1.0 { (0.5, 0.5 / a) } else { (0.5 * a, 0.5) };
    match shape {
        Shape::Disk => (cx * cx + cy * cy).sqrt() / 0.5,
        // quadrado = o mundo ocupa a grade inteira: sem máscara de costa
        Shape::Square => 0.0,
        Shape::Rect => (cx.abs() / ax).max(cy.abs() / ay),
        Shape::Ellipse => ((cx / ax) * (cx / ax) + (cy / ay) * (cy / ay)).sqrt(),
        Shape::Polygon => {
            let ns = sides.clamp(3, 12) as f32;
            let ap = ax.min(ay);
            let mut m = f32::MIN;
            let mut i = 0usize;
            while i < ns as usize {
                let ang = std::f32::consts::TAU * i as f32 / ns;
                m = m.max(cx * ang.cos() + cy * ang.sin());
                i += 1;
            }
            let poly = m / ap;
            let circ = (cx * cx + cy * cy).sqrt() / ap;
            let r = round.clamp(0.0, 1.0);
            poly * (1.0 - r) + circ * r
        }
    }
}

/// Distância para os parâmetros do mundo.
/// Distância normalizada do ponto `(fx, fy)` (frações 0..1) à borda da forma
/// dos parâmetros.
pub fn dist_at(fx: f32, fy: f32, p: &Params) -> f32 {
    distance(fx - 0.5, fy - 0.5, p.shape, p.aspect, p.sides, p.round)
}

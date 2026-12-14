//! Visualização 3D sem placa de vídeo: desenha a peça "na mão", pixel por
//! pixel, numa imagem (rasterização por software).
//!
//! Passos para cada triângulo:
//! 1. gira (matriz de rotação da câmera) e projeta em perspectiva na tela;
//! 2. descarta os que estão de costas (a malha é fechada, eles nunca aparecem);
//! 3. pinta os pixels cobertos, guardando a profundidade de cada pixel num
//!    "z-buffer": só pinta se estiver mais perto que o que já está lá. Assim
//!    a parte da frente sempre cobre a de trás, qualquer que seja a ordem;
//! 4. a cor vem da camada, mais clara ou mais escura conforme o ângulo
//!    entre a face e a luz (iluminação de Lambert).
//!
//! Para bordas lisas, desenha maior (2x) e reduz no fim (supersampling).

use image::RgbaImage;

use crate::colors::Rgb8;
use crate::mesh::LayerMesh;

pub type Vec3 = [f32; 3];
/// Matriz 3x3 (linhas). Usada para girar a peça.
pub type Mat3 = [[f32; 3]; 3];

pub const IDENTITY: Mat3 = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// Produto de matrizes `a * b` (aplica `b` primeiro, depois `a`).
pub fn mat_mul(a: &Mat3, b: &Mat3) -> Mat3 {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum()))
}

pub fn mat_vec(m: &Mat3, v: &Vec3) -> Vec3 {
    std::array::from_fn(|i| m[i][0] * v[0] + m[i][1] * v[1] + m[i][2] * v[2])
}

/// Rotação de `angle` radianos em torno do eixo 0 = X, 1 = Y, 2 = Z.
pub fn rotation(axis: usize, angle: f32) -> Mat3 {
    let (s, c) = angle.sin_cos();
    match axis {
        0 => [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]],
        1 => [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]],
        _ => [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]],
    }
}

/// Corrige o acúmulo de erros de arredondamento depois de muitas rotações
/// (Gram-Schmidt: deixa as linhas perpendiculares e de tamanho 1 de novo).
pub fn orthonormalize(m: &Mat3) -> Mat3 {
    let norm = |v: Vec3| {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-9);
        v.map(|c| c / l)
    };
    let x = norm(m[0]);
    let dot = x[0] * m[1][0] + x[1] * m[1][1] + x[2] * m[1][2];
    let y = norm([m[1][0] - dot * x[0], m[1][1] - dot * x[1], m[1][2] - dot * x[2]]);
    let z = cross(x, y);
    [x, y, z]
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// Vistas prontas. A peça fica deitada (Z = espessura, apontando para cima).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Preset {
    /// De cima: o desenho como no 2D.
    Top,
    /// Por baixo: a peça virada, mostrando o fundo (a face que fica na mesa).
    Bottom,
    /// De frente, na altura da mesa.
    Front,
    /// Do lado direito.
    Side,
    /// Em diagonal, de cima: mostra frente, lado e relevo.
    Iso,
}

impl Preset {
    pub fn rotation(self) -> Mat3 {
        let deg = f32::to_radians;
        match self {
            Preset::Top => IDENTITY,
            Preset::Bottom => rotation(1, std::f32::consts::PI),
            Preset::Front => rotation(0, deg(-90.0)),
            Preset::Side => mat_mul(&rotation(0, deg(-90.0)), &rotation(2, deg(-90.0))),
            Preset::Iso => mat_mul(&rotation(0, deg(-52.0)), &rotation(2, deg(-28.0))),
        }
    }
}

/// Câmera: como a peça está girada e o zoom (1 = cabe na tela).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Camera {
    pub rotation: Mat3,
    pub zoom: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self { rotation: Preset::Iso.rotation(), zoom: 1.0 }
    }
}

struct Tri {
    v: [Vec3; 3],
    normal: Vec3,
    color: Rgb8,
}

/// Triângulos prontos para desenhar, já centralizados na origem.
pub struct Scene {
    tris: Vec<Tri>,
    /// Raio da esfera que envolve a peça (para enquadrar).
    radius: f32,
}

impl Scene {
    pub fn new(layers: &[LayerMesh]) -> Self {
        let mut min = [f32::MAX; 3];
        let mut max = [f32::MIN; 3];
        for v in layers.iter().flat_map(|l| l.triangles.iter().flatten()) {
            for k in 0..3 {
                min[k] = min[k].min(v[k]);
                max[k] = max[k].max(v[k]);
            }
        }
        if min[0] > max[0] {
            return Self { tris: Vec::new(), radius: 1.0 };
        }
        let center: Vec3 = std::array::from_fn(|k| (min[k] + max[k]) / 2.0);
        let radius = (0..3).map(|k| (max[k] - min[k]).powi(2)).sum::<f32>().sqrt() / 2.0;

        let mut tris = Vec::new();
        for l in layers {
            for t in &l.triangles {
                let v = t.map(|p| sub(p, center));
                let n = cross(sub(v[1], v[0]), sub(v[2], v[0]));
                let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                if len <= 0.0 {
                    continue;
                }
                tris.push(Tri { v, normal: n.map(|c| c / len), color: l.color });
            }
        }
        Self { tris, radius: radius.max(1e-3) }
    }

    pub fn is_empty(&self) -> bool {
        self.tris.is_empty()
    }

    pub fn triangle_count(&self) -> usize {
        self.tris.len()
    }

    /// Desenha a peça numa imagem `width` x `height` com fundo transparente.
    /// `supersample` = quantas vezes maior desenhar antes de reduzir (1 ou 2).
    pub fn render(&self, cam: &Camera, width: u32, height: u32, supersample: u32) -> RgbaImage {
        let ss = supersample.clamp(1, 3);
        let (w, h) = ((width * ss).max(1) as usize, (height * ss).max(1) as usize);
        let mut color = vec![[0u8; 4]; w * h];
        let mut depth = vec![0f32; w * h]; // 1/distância: maior = mais perto

        // Câmera a 3,5 raios do centro; `focal` faz o raio ocupar ~45% da tela.
        let dist = self.radius * 3.5;
        let focal = 0.45 * w.min(h) as f32 * cam.zoom.max(0.05) * dist / self.radius;
        let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);

        // Luz vindo de cima, um pouco da esquerda e da frente.
        let light = {
            let l: Vec3 = [-0.35, 0.55, 0.75];
            let n = (l[0] * l[0] + l[1] * l[1] + l[2] * l[2]).sqrt();
            l.map(|c| c / n)
        };

        for t in &self.tris {
            let n = mat_vec(&cam.rotation, &t.normal);
            // Projeção: (x, y, 1/d) na tela. `d` = distância até a câmera.
            let p = t.v.map(|v| {
                let r = mat_vec(&cam.rotation, &v);
                let inv = 1.0 / (dist - r[2]).max(1e-3);
                [cx + r[0] * focal * inv, cy - r[1] * focal * inv, inv]
            });
            // Área com sinal na tela: >= 0 = triângulo de costas (o y da tela
            // cresce para baixo, por isso o sinal fica invertido).
            let area = (p[1][0] - p[0][0]) * (p[2][1] - p[0][1]) - (p[1][1] - p[0][1]) * (p[2][0] - p[0][0]);
            if area >= -1e-6 {
                continue;
            }

            let light_amount = (n[0] * light[0] + n[1] * light[1] + n[2] * light[2]).max(0.0);
            let shade = 0.36 + 0.64 * light_amount;
            let rgba = {
                let c = t.color.map(|c| (c as f32 * shade).round().clamp(0.0, 255.0) as u8);
                [c[0], c[1], c[2], 255]
            };
            fill_triangle(&p, area, rgba, w, h, &mut color, &mut depth);
        }

        downsample(&color, w, h, ss, width.max(1), height.max(1))
    }
}

/// Pinta um triângulo já projetado (com teste de profundidade).
fn fill_triangle(
    p: &[[f32; 3]; 3],
    area: f32,
    rgba: [u8; 4],
    w: usize,
    h: usize,
    color: &mut [[u8; 4]],
    depth: &mut [f32],
) {
    let min_x = p.iter().map(|v| v[0]).fold(f32::MAX, f32::min).floor().max(0.0) as usize;
    let max_x = p.iter().map(|v| v[0]).fold(f32::MIN, f32::max).ceil().min(w as f32 - 1.0);
    let min_y = p.iter().map(|v| v[1]).fold(f32::MAX, f32::min).floor().max(0.0) as usize;
    let max_y = p.iter().map(|v| v[1]).fold(f32::MIN, f32::max).ceil().min(h as f32 - 1.0);
    if max_x < 0.0 || max_y < 0.0 {
        return;
    }
    let (max_x, max_y) = (max_x as usize, max_y as usize);

    // "Funções de aresta": de que lado de cada aresta o ponto está.
    // Dentro do triângulo = os três valores com o mesmo sinal da área.
    let edge = |a: &[f32; 3], b: &[f32; 3], x: f32, y: f32| (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0]);
    let inv_area = 1.0 / area;
    for y in min_y..=max_y {
        let py = y as f32 + 0.5;
        for x in min_x..=max_x {
            let px = x as f32 + 0.5;
            // Pesos baricêntricos (quanto cada canto "puxa" o ponto).
            let w0 = edge(&p[1], &p[2], px, py) * inv_area;
            let w1 = edge(&p[2], &p[0], px, py) * inv_area;
            let w2 = edge(&p[0], &p[1], px, py) * inv_area;
            if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                continue;
            }
            // 1/distância varia de forma linear na tela (perspectiva correta).
            let z = w0 * p[0][2] + w1 * p[1][2] + w2 * p[2][2];
            let i = y * w + x;
            if z > depth[i] {
                depth[i] = z;
                color[i] = rgba;
            }
        }
    }
}

/// Reduz a imagem `ss` vezes tirando a média de cada bloco `ss` x `ss`.
/// A cor é ponderada pela transparência: borda da peça sobre o fundo vazio
/// fica semitransparente, sem escurecer.
fn downsample(src: &[[u8; 4]], w: usize, h: usize, ss: u32, out_w: u32, out_h: u32) -> RgbaImage {
    let ss = ss as usize;
    if ss == 1 {
        return RgbaImage::from_raw(out_w, out_h, src.iter().flatten().copied().collect())
            .unwrap_or_else(|| RgbaImage::new(out_w, out_h));
    }
    RgbaImage::from_fn(out_w, out_h, |x, y| {
        let mut sum = [0u32; 4];
        for dy in 0..ss {
            for dx in 0..ss {
                let (sx, sy) = (x as usize * ss + dx, y as usize * ss + dy);
                if sx >= w || sy >= h {
                    continue;
                }
                let c = src[sy * w + sx];
                let a = c[3] as u32;
                for k in 0..3 {
                    sum[k] += c[k] as u32 * a;
                }
                sum[3] += a;
            }
        }
        let n = (ss * ss) as u32;
        if sum[3] == 0 {
            return image::Rgba([0, 0, 0, 0]);
        }
        let rgb: [u8; 3] = std::array::from_fn(|k| (sum[k] / sum[3]) as u8);
        image::Rgba([rgb[0], rgb[1], rgb[2], (sum[3] / n) as u8])
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::{self, MeshParams};
    use crate::vectorize::{LayerGeometry, Shape, VectorResult};

    /// Placa quadrada vermelha 10x10 mm com 2 mm de altura.
    fn plate() -> Vec<LayerMesh> {
        let v = VectorResult {
            svg: String::new(),
            path_count: 1,
            width_mm: 10.0,
            height_mm: 10.0,
            layers: Vec::new(),
            geometry: vec![LayerGeometry {
                color: [255, 0, 0],
                shapes: vec![Shape {
                    outer: vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]],
                    holes: vec![],
                }],
            }],
            px_width: 10,
            px_height: 10,
            crop_x: 0,
            crop_y: 0,
        };
        mesh::build_meshes(&v, &MeshParams { base_mm: 2.0, ..Default::default() })
    }

    #[test]
    fn de_cima_ve_a_tampa_no_meio_e_fundo_vazio_nos_cantos() {
        let scene = Scene::new(&plate());
        let cam = Camera { rotation: Preset::Top.rotation(), zoom: 1.0 };
        let img = scene.render(&cam, 100, 100, 1);
        let center = img.get_pixel(50, 50).0;
        assert_eq!(center[3], 255);
        assert!(center[0] > 150 && center[1] == 0, "{center:?}");
        assert_eq!(img.get_pixel(1, 1).0[3], 0);
    }

    #[test]
    fn virar_180_mostra_o_fundo() {
        // Virada de costas, a peça continua visível (o fundo dela).
        let scene = Scene::new(&plate());
        let cam = Camera { rotation: rotation(0, std::f32::consts::PI), zoom: 1.0 };
        let img = scene.render(&cam, 60, 60, 2);
        assert_eq!(img.get_pixel(30, 30).0[3], 255);
    }

    #[test]
    fn rotacao_continua_ortonormal() {
        let mut m = IDENTITY;
        for i in 0..1000 {
            m = orthonormalize(&mat_mul(&m, &rotation(i % 3, 0.123)));
        }
        let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
        assert!((det - 1.0).abs() < 1e-4);
    }
}

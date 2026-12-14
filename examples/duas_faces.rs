//! Peça de duas faces: frente colorida em cima, verso colorido embaixo e
//! miolo na cor do contorno. As cores das duas faces vêm de uma paleta só
//! (os mesmos filamentos), e cada face é "embutida": as cores ficam lado a
//! lado na mesma altura, com a superfície lisa.
//!
//! O verso precisa estar no mesmo tamanho de imagem que a frente, já
//! espelhado e alinhado (como visto *através* da peça, de cima).
//!
//! Uso: cargo run --release --example duas_faces -- frente.png verso.png pasta_saida
//!        [cores] [largura_mm] [face_mm] [espessura_mm]

use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;

use image::{GrayImage, Luma, RgbImage};

use criador_modelos::colors::{self, hex};
use criador_modelos::mesh::{self, LayerMesh};
use criador_modelos::model3mf;
use criador_modelos::processing;
use criador_modelos::render3d::{Camera, Preset, Scene};
use criador_modelos::vectorize;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 4 {
        eprintln!("Uso: duas_faces <frente> <verso_alinhado> <pasta_saida> [cores] [largura_mm] [face_mm] [espessura_mm]");
        std::process::exit(2);
    }
    let out = Path::new(&args[3]);
    fs::create_dir_all(out).expect("criar pasta de saída");
    let count: usize = args.get(4).map_or(4, |a| a.parse().expect("cores"));
    let number = |i: usize, default: f64| args.get(i).map_or(default, |a| a.parse().expect("medida"));
    let (width_mm, face_mm, total_mm) = (number(5, 50.0), number(6, 0.6), number(7, 4.0));

    // 800 px no maior lado: ~0,06 mm por pixel numa peça de 50 mm, bem
    // menor que o bico de 0,4 mm, e a malha fica leve.
    let side = 800;
    let load = |p: &str| image::open(p).expect("abrir imagem").to_rgba8();
    let (front, back) = (load(&args[1]), load(&args[2]));
    assert_eq!(front.dimensions(), back.dimensions(), "frente e verso precisam ter o mesmo tamanho");
    let faces = [front, back].map(|img| {
        let rgb = processing::prepare_rgb(&img, side);
        let alpha = processing::prepare_alpha(&img, side)
            .unwrap_or_else(|| GrayImage::from_pixel(rgb.width(), rgb.height(), Luma([255])));
        (rgb, alpha)
    });
    let (w, h) = faces[0].0.dimensions();

    // Paleta única: detecta as cores nas duas imagens empilhadas.
    let mut rgb = RgbImage::new(w, h * 2);
    let mut alpha = GrayImage::new(w, h * 2);
    for (i, (r, a)) in faces.iter().enumerate() {
        image::imageops::replace(&mut rgb, r, 0, (i as u32 * h) as i64);
        image::imageops::replace(&mut alpha, a, 0, (i as u32 * h) as i64);
    }
    let q = colors::quantize_with(&rgb, Some(&alpha), Some(count));
    let n = (w * h) as usize;
    let labels = [&q.labels[..n], &q.labels[n..]];

    // Cores da peça: a mais escura (contorno) primeiro = filamento 1 e miolo.
    let luma = |c: [u8; 3]| 299 * c[0] as u32 + 587 * c[1] as u32 + 114 * c[2] as u32;
    let mut order: Vec<usize> = (0..q.palette.len()).filter(|&i| i != q.background).collect();
    order.sort_by_key(|&i| luma(q.palette[i]));
    let dark = order[0];
    println!("Paleta ({} cores):", order.len());
    for (k, &i) in order.iter().enumerate() {
        println!("  filamento {}: {}", k + 1, hex(q.palette[i]));
    }

    // Máscaras: face de cima (frente), face de baixo (verso), miolo.
    // Silhueta da peça = o que qualquer uma das imagens cobre, sem pinças
    // (ver `remove_pinches`). As duas faces e o miolo usam esta silhueta;
    // onde só uma imagem tem desenho, a outra face fica com o contorno.
    let mut support: Vec<Option<usize>> = (0..n)
        .map(|p| (labels[0][p] != q.background as u8 || labels[1][p] != q.background as u8).then_some(0))
        .collect();
    remove_pinches(&mut support, w as usize, h as usize);
    let core: Vec<bool> = support.iter().map(Option::is_some).collect();
    let mask_of = |ink: &dyn Fn(usize) -> bool| {
        GrayImage::from_fn(w, h, |x, y| Luma([if ink((y * w + x) as usize) { 0 } else { 255 }]))
    };
    let grids: Vec<Vec<Option<usize>>> = (0..2)
        .map(|face| {
            let mut g: Vec<Option<usize>> = (0..n)
                .map(|p| {
                    let l = labels[face][p] as usize;
                    core[p].then_some(if l != q.background { l } else { dark })
                })
                .collect();
            // A silhueta já não tem pinças, então aqui só mudam cores
            // dentro dela (nunca o contorno da peça).
            remove_pinches(&mut g, w as usize, h as usize);
            g
        })
        .collect();
    let face_color = |face: usize, p: usize| grids[face][p];
    let mut masks = Vec::new(); // (cor, máscara); ordem: frente x cores, verso x cores, miolo
    for grid in &grids {
        for &c in &order {
            masks.push((q.palette[c], mask_of(&|p| grid[p] == Some(c))));
        }
    }
    masks.push((q.palette[dark], mask_of(&|p| core[p])));
    for (face, name) in [(0, "frente"), (1, "verso")] {
        let img = RgbImage::from_fn(w, h, |x, y| {
            let p = (y * w + x) as usize;
            image::Rgb(face_color(face, p).map_or([255, 255, 255], |c| q.palette[c]))
        });
        img.save(out.join(format!("cores_{name}.png"))).expect("salvar prévia de cores");
    }

    // Contorno exato dos pixels: cores vizinhas dividem a mesma borda, sem
    // fresta nem sobreposição. Recorta na silhueta: largura em mm = peça.
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for (p, _) in core.iter().enumerate().filter(|(_, c)| **c) {
        let (x, y) = (p as u32 % w, p as u32 / w);
        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
    }
    let mm_per_px = width_mm / (x1 - x0) as f64;
    let height_mm = (y1 - y0) as f64 * mm_per_px;
    let shapes: Vec<_> = masks.iter().map(|(_, m)| vectorize::trace_pixel_shapes(m)).collect();
    let slab = |index: usize, z0: f64, z1: f64| {
        let mut t = Vec::new();
        mesh::extrude_px_shapes(&shapes[index], mm_per_px, [x0 as f64, y0 as f64], (y1 - y0) as f64, z0, z1, &mut t);
        t
    };

    // Partes: o preto em três (verso, miolo, frente: sólidos separados que
    // só encostam), as outras cores com as duas faces juntas. Partes da
    // mesma cor usam o mesmo filamento no 3MF.
    let k = order.len();
    let (top, bottom) = ((total_mm - face_mm, total_mm), (0.0, face_mm));
    let mut meshes: Vec<LayerMesh> = vec![
        LayerMesh { color: q.palette[dark], triangles: slab(k, bottom.0, bottom.1) },
        LayerMesh { color: q.palette[dark], triangles: slab(2 * k, face_mm, total_mm - face_mm) },
        LayerMesh { color: q.palette[dark], triangles: slab(0, top.0, top.1) },
    ];
    for (j, &c) in order.iter().enumerate().skip(1) {
        let mut triangles = slab(j, top.0, top.1);
        triangles.extend(slab(k + j, bottom.0, bottom.1));
        meshes.push(LayerMesh { color: q.palette[c], triangles });
    }

    let title = Path::new(&args[1]).file_stem().map_or("peca".into(), |s| s.to_string_lossy().into_owned());
    let file = BufWriter::new(File::create(out.join("modelo.3mf")).expect("criar 3MF"));
    model3mf::write_3mf(&meshes, &title, file).expect("salvar 3MF");

    let scene = Scene::new(&meshes);
    for (name, preset) in [("3d_iso.png", Preset::Iso), ("3d_cima.png", Preset::Top), ("3d_baixo.png", Preset::Bottom)] {
        let cam = Camera { rotation: preset.rotation(), zoom: 1.0 };
        scene.render(&cam, 900, 900, 2).save(out.join(name)).expect("salvar prévia 3D");
    }
    let tris: usize = meshes.iter().map(|m| m.triangles.len()).sum();
    println!("{width_mm:.1} x {height_mm:.1} x {total_mm:.1} mm, {tris} triângulos -> {}", out.display());
}

/// Tira as "pinças": uma cor que, num quadrado 2x2, ocupa só uma diagonal
/// (padrão xadrez para aquela cor). No sólido isso vira uma aresta usada
/// por quatro faces ("não-manifold"), que os fatiadores reclamam. Vale para
/// qualquer cor e para o vazio. Resolve pintando um pixel da outra diagonal
/// com a cor da diagonal (o vazio nunca se espalha: aí o vazio é que é
/// preenchido). Repete até sumir.
fn remove_pinches(g: &mut [Option<usize>], w: usize, h: usize) {
    for _ in 0..16 {
        let mut changed = false;
        for y in 0..h.saturating_sub(1) {
            for x in 0..w.saturating_sub(1) {
                // a b
                // c d
                let (a, b, c, d) = (y * w + x, y * w + x + 1, (y + 1) * w + x, (y + 1) * w + x + 1);
                for (p, q, r, s) in [(a, d, b, c), (b, c, a, d)] {
                    // `p` e `q` na diagonal com a mesma cor, que falta em `r` e `s`.
                    if g[p] == g[q] && g[r] != g[p] && g[s] != g[p] {
                        if g[p].is_some() {
                            g[r] = g[p];
                        } else {
                            g[p] = g[r];
                        }
                        changed = true;
                        break;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }
}

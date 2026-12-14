//! Pipeline completo pela linha de comando (sem janela): detecta as cores,
//! vetoriza e gera SVG, 3MF e uma prévia 3D em PNG.
//!
//! Uso: cargo run --release --example modelo -- entrada.png pasta_saida [cores] [largura_mm] [base_mm] [relevo_mm]
//!   cores: número (até N cores na peça) ou "auto" (padrão).

use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;

use criador_modelos::colors::{self, Document, hex};
use criador_modelos::mesh::{self, MeshParams};
use criador_modelos::model3mf;
use criador_modelos::processing;
use criador_modelos::render3d::{Camera, Preset, Scene};
use criador_modelos::vectorize::{self, VectorParams};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("Uso: modelo <entrada> <pasta_saida> [cores|auto] [largura_mm]");
        std::process::exit(2);
    }
    let input = Path::new(&args[1]);
    let out = Path::new(&args[2]);
    fs::create_dir_all(out).expect("não consegui criar a pasta de saída");
    let count = args.get(3).filter(|a| *a != "auto").map(|a| a.parse().expect("cores deve ser número ou auto"));
    let number = |i: usize, default: f64| args.get(i).map_or(default, |a| a.parse().expect("medida deve ser número"));
    let width_mm = number(4, 50.0);
    let mesh_params = MeshParams { base_mm: number(5, 3.0), relief_mm: number(6, 1.0), stacked: true };

    let img = image::open(input).expect("não consegui abrir a imagem").to_rgba8();
    let side = processing::DEFAULT_MAX_SIDE;
    let rgb = processing::prepare_rgb(&img, side);
    let alpha = processing::prepare_alpha(&img, side);

    let doc = Document::from_quantized(colors::quantize_with(&rgb, alpha.as_ref(), count));
    println!("{} cores:", doc.entries.len());
    for e in &doc.entries {
        let bg = if e.background { "  (fundo)" } else { "" };
        println!("  {}  {:5.1}%{bg}", hex(e.color), e.coverage * 100.0);
    }
    doc.to_rgb().save(out.join("cores.png")).expect("salvar cores.png");

    let layers = colors::build_layers(&doc, true, 1.0);
    let refs: Vec<_> = layers.iter().map(|l| (l.color, &l.mask)).collect();
    let params = VectorParams { width_mm, ..Default::default() };
    let vector = vectorize::vectorize_layers(doc.width, doc.height, &refs, &params);
    fs::write(out.join("vetor.svg"), &vector.svg).expect("salvar vetor.svg");

    let meshes = mesh::build_meshes(&vector, &mesh_params);
    let file = BufWriter::new(File::create(out.join("modelo.3mf")).expect("criar modelo.3mf"));
    let title = input.file_stem().map_or("modelo".into(), |s| s.to_string_lossy().into_owned());
    model3mf::write_3mf(&meshes, &title, file).expect("salvar modelo.3mf");

    let scene = Scene::new(&meshes);
    for (name, preset) in [("3d_iso.png", Preset::Iso), ("3d_frente.png", Preset::Front), ("3d_cima.png", Preset::Top)] {
        let start = std::time::Instant::now();
        let cam = Camera { rotation: preset.rotation(), zoom: 1.0 };
        let shot = scene.render(&cam, 900, 700, 2);
        println!("{name}: {} triângulos em {:?}", scene.triangle_count(), start.elapsed());
        shot.save(out.join(name)).expect("salvar prévia 3D");
    }
    println!(
        "{} formas, {:.1} x {:.1} x {:.1} mm -> {}",
        vector.path_count,
        vector.width_mm,
        vector.height_mm,
        mesh_params.total_height(meshes.len()),
        out.display()
    );
}

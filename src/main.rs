//! Criador de Modelos — imagem -> preto e branco -> SVG para o slicer.

// Em release no Windows, não abre janela de terminal junto.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod worker;

fn main() -> eframe::Result {
    // Permite abrir direto: `criador_modelos foto.png`
    let initial = std::env::args_os().nth(1).map(std::path::PathBuf::from);

    // Ícone do pelicano embutido no executável: `include_bytes!` copia o PNG
    // para dentro do binário na compilação, então não depende de arquivo externo.
    let icone = eframe::icon_data::from_png_bytes(include_bytes!(
        "../assets/icon/criador-modelos-256.png"
    ))
    .expect("ícone PNG inválido");

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Criador de Modelos")
            .with_icon(icone)
            // No Linux (Wayland/GNOME) este id liga a janela ao atalho
            // `criador-modelos.desktop`, para o ícone aparecer na barra.
            .with_app_id("criador-modelos")
            .with_inner_size([1280.0, 820.0])
            .with_min_inner_size([800.0, 500.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };

    eframe::run_native(
        "Criador de Modelos",
        options,
        Box::new(|cc| Ok(Box::new(app::CriadorApp::new(cc, initial)))),
    )
}

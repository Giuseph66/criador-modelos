//! Aba 3D: a peça como vai sair da impressora, girando com o mouse.
//!
//! O desenho em si é feito por `criador_modelos::render3d` (sem placa de
//! vídeo). Aqui ficam os controles e o "quando redesenhar": só quando a
//! câmera, o tamanho da área ou a peça mudam.

use std::f32::consts::{FRAC_PI_2, PI};
use std::sync::Arc;

use eframe::egui::{self, Color32, Pos2, Rect, Sense, Vec2, pos2};

use criador_modelos::mesh::{self, MeshParams};
use criador_modelos::render3d::{self, Camera, Mat3, Preset, Scene};
use criador_modelos::vectorize::VectorResult;

use super::mat;
use super::theme::{INK, MAT_INK, display, icons, muted};
use super::widgets::{ghost, pill, primary, secondary};

/// Velocidade do giro animado dos botões (radianos por segundo).
const SPIN_SPEED: f32 = PI / 0.35;
/// Sensibilidade do arrasto (radianos por ponto de tela).
const DRAG_SPEED: f32 = 0.008;
/// Maior lado da imagem desenhada (px). Acima disso a imagem é ampliada.
const MAX_RENDER_SIDE: f32 = 1600.0;

/// Pedido da aba 3D para o app.
pub enum Action {
    None,
    /// Abrir a peça no fatiador instalado (exporta um 3MF temporário).
    OpenInSlicer,
}

/// Identifica a peça desenhada: resultado do vetor + alturas.
type SceneKey = (u64, MeshParams);

/// Tudo que muda a imagem. Se for igual ao último desenho, não redesenha.
#[derive(Clone, PartialEq)]
struct DrawKey {
    camera: Camera,
    size: [u32; 2],
    supersample: u32,
    scene: SceneKey,
}

#[derive(Default)]
pub struct Viewer3d {
    camera: Camera,
    /// Giro animado em andamento: (eixo, ângulo que falta).
    spin: Option<(usize, f32)>,
    scene: Option<(SceneKey, Arc<Scene>)>,
    texture: Option<egui::TextureHandle>,
    drawn: Option<DrawKey>,
}

impl Viewer3d {
    /// Gira `angle` em torno de um eixo da peça (0 = X, 1 = Y, 2 = Z), com
    /// animação. Clicar de novo no mesmo eixo soma (90° + 90° = virar).
    fn spin_by(&mut self, axis: usize, angle: f32) {
        match &mut self.spin {
            Some((a, remaining)) if *a == axis => *remaining += angle,
            _ => {
                self.finish_spin();
                self.spin = Some((axis, angle));
            }
        }
    }

    /// Termina na hora um giro em andamento.
    fn finish_spin(&mut self) {
        if let Some((axis, remaining)) = self.spin.take() {
            self.rotate_model(axis, remaining);
        }
    }

    /// Gira a peça em torno do próprio eixo: multiplica pela direita
    /// (a rotação nova é aplicada antes da rotação da câmera).
    fn rotate_model(&mut self, axis: usize, angle: f32) {
        let r = render3d::mat_mul(&self.camera.rotation, &render3d::rotation(axis, angle));
        self.camera.rotation = render3d::orthonormalize(&r);
    }

    /// Gira em torno dos eixos da tela (arrastar o mouse): multiplica pela
    /// esquerda, então o giro segue a mão, qualquer que seja a posição da peça.
    fn rotate_screen(&mut self, delta: Vec2) {
        let r: Mat3 = render3d::mat_mul(
            &render3d::rotation(1, delta.x * DRAG_SPEED),
            &render3d::rotation(0, delta.y * DRAG_SPEED),
        );
        self.camera.rotation = render3d::orthonormalize(&render3d::mat_mul(&r, &self.camera.rotation));
    }

    fn set_view(&mut self, preset: Preset) {
        self.spin = None;
        self.camera.rotation = preset.rotation();
    }

    /// Avança a animação do giro de acordo com o tempo do quadro.
    fn animate(&mut self, ctx: &egui::Context) {
        let Some((axis, remaining)) = self.spin else { return };
        let dt = ctx.input(|i| i.stable_dt).min(0.05);
        let step = (SPIN_SPEED * dt).min(remaining.abs()) * remaining.signum();
        self.rotate_model(axis, step);
        let left = remaining - step;
        self.spin = (left.abs() > 1e-4).then_some((axis, left));
        ctx.request_repaint();
    }

    /// Peça pronta para desenhar; refaz a malha se o vetor ou as alturas mudaram.
    fn scene_for(&mut self, id: u64, vector: &VectorResult, params: &MeshParams) -> Arc<Scene> {
        let key = (id, params.clone());
        match &self.scene {
            Some((k, scene)) if *k == key => Arc::clone(scene),
            _ => {
                let scene = Arc::new(Scene::new(&mesh::build_meshes(vector, params)));
                self.scene = Some((key, Arc::clone(&scene)));
                scene
            }
        }
    }

    /// Barra de controles + área 3D. `source` = (id do resultado, vetor).
    pub fn ui(&mut self, ui: &mut egui::Ui, source: Option<(u64, &VectorResult)>, params: &MeshParams) -> Action {
        let mut action = Action::None;
        self.controls(ui, source.is_some(), &mut action);
        ui.add_space(6.0);

        let area = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(area, Sense::click_and_drag());
        mat::paint_mat(ui.painter(), area, None);

        let Some((id, vector)) = source else {
            ui.put(Rect::from_center_size(area.center(), Vec2::splat(32.0)), egui::Spinner::new().size(28.0));
            return action;
        };

        // --- Mouse: arrastar gira, rolar aproxima, clique duplo recentraliza.
        if response.dragged() {
            self.spin = None;
            self.rotate_screen(response.drag_delta());
        }
        let mut zooming = false;
        if response.hovered() {
            let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            if scroll != 0.0 || pinch != 1.0 {
                self.camera.zoom = (self.camera.zoom * (scroll * 0.0015).exp() * pinch).clamp(0.2, 8.0);
                zooming = true;
            }
        }
        if response.double_clicked() {
            self.camera = Camera::default();
            self.spin = None;
        }
        self.animate(ui.ctx());

        let scene = self.scene_for(id, vector, params);
        if scene.is_empty() {
            ui.painter().text(
                area.center(),
                egui::Align2::CENTER_CENTER,
                "Nada para mostrar: todas as cores estão como fundo.",
                egui::FontId::proportional(15.0),
                MAT_INK,
            );
            return action;
        }

        // --- Desenha (só se algo mudou). Mexendo = rápido; parado = bordas lisas.
        let moving = response.dragged() || self.spin.is_some() || zooming;
        let ppp = ui.ctx().pixels_per_point();
        let px = area.size() * ppp;
        let fit = (MAX_RENDER_SIDE / px.x.max(px.y)).min(1.0);
        let size = [(px.x * fit).round().max(1.0) as u32, (px.y * fit).round().max(1.0) as u32];
        let key = DrawKey {
            camera: self.camera,
            size,
            supersample: if moving { 1 } else { 2 },
            scene: (id, params.clone()),
        };
        if self.drawn.as_ref() != Some(&key) || self.texture.is_none() {
            let img = scene.render(&key.camera, size[0], size[1], key.supersample);
            let color = egui::ColorImage::from_rgba_unmultiplied([size[0] as usize, size[1] as usize], img.as_raw());
            match &mut self.texture {
                Some(t) => t.set(color, egui::TextureOptions::LINEAR),
                None => self.texture = Some(ui.ctx().load_texture("peca-3d", color, egui::TextureOptions::LINEAR)),
            }
            self.drawn = Some(key);
        }
        if let Some(tex) = &self.texture {
            let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
            ui.painter().image(tex.id(), area, uv, Color32::WHITE);
        }

        pill(
            ui.painter(),
            pos2(area.center().x, area.max.y - 14.0),
            "Arraste para girar, role para aproximar, clique duplo para recentralizar",
        );
        if response.hovered() {
            ui.ctx().set_cursor_icon(if response.dragged() {
                egui::CursorIcon::Grabbing
            } else {
                egui::CursorIcon::Grab
            });
        }
        action
    }

    fn controls(&mut self, ui: &mut egui::Ui, ready: bool, action: &mut Action) {
        ui.horizontal(|ui| {
            ui.label(display("Peça em 3D").size(16.0).color(INK));
            ui.add_space(12.0);

            let views = [
                (Preset::Iso, "Diagonal"),
                (Preset::Top, "Cima"),
                (Preset::Bottom, "Baixo"),
                (Preset::Front, "Frente"),
                (Preset::Side, "Lado"),
            ];
            for (preset, label) in views {
                if ghost(ui, "", label).clicked() {
                    self.set_view(preset);
                }
            }

            ui.add_space(12.0);
            ui.label(muted("Girar 90°"));
            let axes = [
                (0, "X", "Tomba a peça para frente (em torno do eixo X).\nDois cliques: vira de cabeça para baixo."),
                (1, "Y", "Tomba a peça de lado (em torno do eixo Y).\nDois cliques: vira e mostra o fundo."),
                (2, "Z", "Gira a peça deitada na mesa (em torno do eixo Z)."),
            ];
            for (axis, name, tip) in axes {
                if secondary(ui, icons::ARROW_CLOCKWISE, name).on_hover_text(tip).clicked() {
                    self.spin_by(axis, FRAC_PI_2);
                }
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_enabled_ui(ready, |ui| {
                    if primary(ui, icons::ARROW_SQUARE_OUT, "Ver no fatiador")
                        .on_hover_text(
                            "Abre a peça (3MF, uma parte por cor) no fatiador instalado, \
                             para conferir como ela fica na mesa da impressora",
                        )
                        .clicked()
                    {
                        *action = Action::OpenInSlicer;
                    }
                });
                if ghost(ui, icons::FRAME_CORNERS, "").on_hover_text("Recentralizar (clique duplo na peça)").clicked() {
                    self.camera = Camera::default();
                    self.spin = None;
                }
            });
        });
    }
}

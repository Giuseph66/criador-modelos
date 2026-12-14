//! Exportação 3MF: o formato "moderno" dos fatiadores (Orca, Bambu Studio,
//! PrusaSlicer, Cura).
//!
//! Diferente do STL, o 3MF guarda várias peças com nome e cor num arquivo
//! só. Cada camada de cor vira uma *parte* de um único objeto: no fatiador
//! as partes chegam alinhadas e é só escolher um filamento para cada uma.
//!
//! Um arquivo 3MF é um ZIP com três arquivos de texto (XML):
//! - `[Content_Types].xml` — que tipo de arquivo é cada extensão;
//! - `_rels/.rels`          — aponta qual é o modelo principal;
//! - `3D/3dmodel.model`     — o modelo em si: vértices, triângulos e cores;
//! - `Metadata/model_settings.config` — extra lido pelo Orca/Bambu Studio:
//!   nome de cada parte e qual filamento (1, 2, 3...) ela usa. Outros
//!   fatiadores ignoram este arquivo.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::{self, Write};

use flate2::Compression;
use flate2::write::DeflateEncoder;

use crate::colors::hex;
use crate::mesh::LayerMesh;

const CONTENT_TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
 <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
 <Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/>
</Types>
"#;

const RELS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
 <Relationship Target="/3D/3dmodel.model" Id="rel0" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/>
</Relationships>
"#;

/// Grava as camadas como um 3MF. `title` vira o nome do objeto no fatiador.
pub fn write_3mf(layers: &[LayerMesh], title: &str, w: impl Write) -> io::Result<()> {
    let model = model_xml(layers, title);
    let settings = model_settings(layers, title);
    write_zip(
        &[
            ("[Content_Types].xml", CONTENT_TYPES.as_bytes()),
            ("_rels/.rels", RELS.as_bytes()),
            ("3D/3dmodel.model", model.as_bytes()),
            ("Metadata/model_settings.config", settings.as_bytes()),
        ],
        w,
    )
}

/// Escapa os caracteres especiais do XML num texto.
fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Malha indexada: lista de vértices sem repetição + triângulos que apontam
/// para eles. É o que o 3MF pede, e vértices compartilhados deixam a malha
/// "fechada" (sem frestas) para o fatiador.
fn indexed(mesh: &LayerMesh) -> (Vec<[f32; 3]>, Vec<[u32; 3]>) {
    // Chave = bits exatos do f32: os vértices vindos da extrusão são
    // idênticos, então a comparação exata basta.
    let mut index: HashMap<[u32; 3], u32> = HashMap::new();
    let mut vertices = Vec::new();
    let mut triangles = Vec::with_capacity(mesh.triangles.len());
    for t in &mesh.triangles {
        let ids = t.map(|v| {
            *index.entry(v.map(f32::to_bits)).or_insert_with(|| {
                vertices.push(v);
                (vertices.len() - 1) as u32
            })
        });
        // Triângulo degenerado (dois cantos iguais) não tem área: descarta.
        if ids[0] != ids[1] && ids[1] != ids[2] && ids[0] != ids[2] {
            triangles.push(ids);
        }
    }
    (vertices, triangles)
}

fn model_xml(layers: &[LayerMesh], title: &str) -> String {
    let title = xml_escape(title);
    let mut x = String::new();
    // `write!` numa String não falha; o `.ok()` só descarta o Result.
    x.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    x.push_str(
        "<model unit=\"millimeter\" xml:lang=\"pt-BR\" \
         xmlns=\"http://schemas.microsoft.com/3dmanufacturing/core/2015/02\">\n",
    );
    writeln!(x, " <metadata name=\"Title\">{title}</metadata>").ok();
    x.push_str(" <metadata name=\"Application\">Criador de Modelos</metadata>\n");
    x.push_str(" <resources>\n");

    // Uma "base material" por camada: guarda o nome e a cor de exibição.
    x.push_str("  <basematerials id=\"1\">\n");
    for (i, l) in layers.iter().enumerate() {
        let color = hex(l.color).to_uppercase();
        writeln!(x, "   <base name=\"Camada {} {color}\" displaycolor=\"{color}FF\"/>", i + 1).ok();
    }
    x.push_str("  </basematerials>\n");

    // Um objeto por camada (ids 2, 3, ...).
    let (parts, main_id) = object_ids(layers);
    for &(i, id) in &parts {
        let l = &layers[i];
        let (vertices, triangles) = indexed(l);
        let name = format!("Camada {} {}", i + 1, hex(l.color).to_uppercase());
        writeln!(x, "  <object id=\"{id}\" type=\"model\" name=\"{name}\" pid=\"1\" pindex=\"{i}\">").ok();
        x.push_str("   <mesh>\n    <vertices>\n");
        for v in &vertices {
            writeln!(x, "     <vertex x=\"{}\" y=\"{}\" z=\"{}\"/>", v[0], v[1], v[2]).ok();
        }
        x.push_str("    </vertices>\n    <triangles>\n");
        for t in &triangles {
            writeln!(x, "     <triangle v1=\"{}\" v2=\"{}\" v3=\"{}\"/>", t[0], t[1], t[2]).ok();
        }
        x.push_str("    </triangles>\n   </mesh>\n  </object>\n");
    }

    // Objeto principal: junta as camadas como partes de uma peça só.
    writeln!(x, "  <object id=\"{main_id}\" type=\"model\" name=\"{title}\">").ok();
    x.push_str("   <components>\n");
    for (_, id) in &parts {
        writeln!(x, "    <component objectid=\"{id}\"/>").ok();
    }
    x.push_str("   </components>\n  </object>\n");
    x.push_str(" </resources>\n");
    writeln!(x, " <build>\n  <item objectid=\"{main_id}\"/>\n </build>").ok();
    x.push_str("</model>\n");
    x
}

/// Ids dos objetos de cada camada (as camadas vazias ficam de fora) e id
/// do objeto principal. Usado pelos dois XML, que precisam bater.
fn object_ids(layers: &[LayerMesh]) -> (Vec<(usize, usize)>, usize) {
    let parts = layers
        .iter()
        .enumerate()
        .filter(|(_, l)| !l.triangles.is_empty())
        .map(|(i, _)| (i, i + 2))
        .collect();
    (parts, layers.len() + 2)
}

/// Configuração do Orca/Bambu Studio: cada parte com nome e filamento.
/// Cada cor diferente ganha um filamento, na ordem em que aparece (base =
/// filamento 1); partes da mesma cor dividem o mesmo filamento.
fn model_settings(layers: &[LayerMesh], title: &str) -> String {
    let (parts, main_id) = object_ids(layers);
    let mut filament_colors: Vec<crate::colors::Rgb8> = Vec::new();
    let title = xml_escape(title);
    let mut x = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<config>\n");
    writeln!(x, "  <object id=\"{main_id}\">").ok();
    writeln!(x, "    <metadata key=\"name\" value=\"{title}\"/>").ok();
    x.push_str("    <metadata key=\"extruder\" value=\"1\"/>\n");
    for &(layer, id) in &parts {
        let color = layers[layer].color;
        let filament = match filament_colors.iter().position(|&c| c == color) {
            Some(i) => i,
            None => {
                filament_colors.push(color);
                filament_colors.len() - 1
            }
        };
        let name = format!("Cor {} {}", filament + 1, hex(color).to_uppercase());
        writeln!(x, "    <part id=\"{id}\" subtype=\"normal_part\">").ok();
        writeln!(x, "      <metadata key=\"name\" value=\"{name}\"/>").ok();
        writeln!(x, "      <metadata key=\"extruder\" value=\"{}\"/>", filament + 1).ok();
        x.push_str("    </part>\n");
    }
    x.push_str("  </object>\n</config>\n");
    x
}

// =====================================================================
// ZIP mínimo
// =====================================================================

/// Data fixa (1/1/1980, a menor que o ZIP aceita): o arquivo sai igual
/// toda vez que exporta a mesma peça.
const DOS_DATE: u16 = (1 << 5) | 1;

/// Escreve um ZIP com arquivos comprimidos (deflate).
///
/// Formato: para cada arquivo, um cabeçalho local + os dados; no fim, o
/// "diretório central" (índice com a posição de cada arquivo) e o registro
/// de fim de arquivo. Números em little-endian.
fn write_zip(files: &[(&str, &[u8])], mut out: impl Write) -> io::Result<()> {
    struct Entry<'a> {
        name: &'a str,
        crc: u32,
        compressed: u32,
        size: u32,
        offset: u32,
    }

    let mut offset = 0u32;
    let mut entries = Vec::new();
    for &(name, data) in files {
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(data)?;
        let packed = encoder.finish()?;
        let e = Entry {
            name,
            crc: crc32fast::hash(data),
            compressed: packed.len() as u32,
            size: data.len() as u32,
            offset,
        };

        let mut h = Vec::with_capacity(30 + name.len());
        h.extend_from_slice(&0x0403_4b50u32.to_le_bytes()); // assinatura
        h.extend_from_slice(&20u16.to_le_bytes()); // versão necessária (2.0)
        h.extend_from_slice(&0u16.to_le_bytes()); // flags
        h.extend_from_slice(&8u16.to_le_bytes()); // método 8 = deflate
        h.extend_from_slice(&0u16.to_le_bytes()); // hora
        h.extend_from_slice(&DOS_DATE.to_le_bytes()); // data
        h.extend_from_slice(&e.crc.to_le_bytes());
        h.extend_from_slice(&e.compressed.to_le_bytes());
        h.extend_from_slice(&e.size.to_le_bytes());
        h.extend_from_slice(&(name.len() as u16).to_le_bytes());
        h.extend_from_slice(&0u16.to_le_bytes()); // campo extra: nenhum
        h.extend_from_slice(name.as_bytes());
        out.write_all(&h)?;
        out.write_all(&packed)?;
        offset += (h.len() + packed.len()) as u32;
        entries.push(e);
    }

    let dir_start = offset;
    let mut dir = Vec::new();
    for e in &entries {
        dir.extend_from_slice(&0x0201_4b50u32.to_le_bytes()); // assinatura
        dir.extend_from_slice(&20u16.to_le_bytes()); // feito pela versão
        dir.extend_from_slice(&20u16.to_le_bytes()); // versão necessária
        dir.extend_from_slice(&0u16.to_le_bytes()); // flags
        dir.extend_from_slice(&8u16.to_le_bytes()); // deflate
        dir.extend_from_slice(&0u16.to_le_bytes()); // hora
        dir.extend_from_slice(&DOS_DATE.to_le_bytes()); // data
        dir.extend_from_slice(&e.crc.to_le_bytes());
        dir.extend_from_slice(&e.compressed.to_le_bytes());
        dir.extend_from_slice(&e.size.to_le_bytes());
        dir.extend_from_slice(&(e.name.len() as u16).to_le_bytes());
        dir.extend_from_slice(&[0; 2 + 2 + 2 + 2]); // extra, comentário, disco, atributos internos
        dir.extend_from_slice(&0u32.to_le_bytes()); // atributos externos
        dir.extend_from_slice(&e.offset.to_le_bytes());
        dir.extend_from_slice(e.name.as_bytes());
    }
    out.write_all(&dir)?;

    // Fim do diretório central.
    let n = entries.len() as u16;
    let mut end = Vec::with_capacity(22);
    end.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    end.extend_from_slice(&[0; 4]); // número do disco / disco do diretório
    end.extend_from_slice(&n.to_le_bytes());
    end.extend_from_slice(&n.to_le_bytes());
    end.extend_from_slice(&(dir.len() as u32).to_le_bytes());
    end.extend_from_slice(&dir_start.to_le_bytes());
    end.extend_from_slice(&0u16.to_le_bytes()); // comentário
    out.write_all(&end)?;
    out.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube() -> LayerMesh {
        // Cubo 1x1x1 feito de triângulos soltos (como sai da extrusão).
        let p = |x: f32, y: f32, z: f32| [x, y, z];
        let quads = [
            [p(0., 0., 0.), p(0., 1., 0.), p(1., 1., 0.), p(1., 0., 0.)],
            [p(0., 0., 1.), p(1., 0., 1.), p(1., 1., 1.), p(0., 1., 1.)],
            [p(0., 0., 0.), p(1., 0., 0.), p(1., 0., 1.), p(0., 0., 1.)],
            [p(1., 1., 0.), p(0., 1., 0.), p(0., 1., 1.), p(1., 1., 1.)],
            [p(0., 1., 0.), p(0., 0., 0.), p(0., 0., 1.), p(0., 1., 1.)],
            [p(1., 0., 0.), p(1., 1., 0.), p(1., 1., 1.), p(1., 0., 1.)],
        ];
        let triangles = quads.iter().flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]).collect();
        LayerMesh { color: [200, 30, 30], triangles }
    }

    #[test]
    fn vertices_repetidos_viram_um_so() {
        let (v, t) = indexed(&cube());
        assert_eq!(v.len(), 8);
        assert_eq!(t.len(), 12);
    }

    #[test]
    fn zip_tem_assinaturas_e_indice() {
        let mut bytes = Vec::new();
        write_3mf(&[cube()], "Teste <1>", &mut bytes).unwrap();
        assert_eq!(&bytes[..4], &[0x50, 0x4b, 0x03, 0x04]); // "PK\3\4"
        let end = &bytes[bytes.len() - 22..];
        assert_eq!(&end[..4], &[0x50, 0x4b, 0x05, 0x06]);
        assert_eq!(u16::from_le_bytes([end[10], end[11]]), 4); // 4 arquivos
    }

    #[test]
    fn modelo_tem_cor_e_nome_escapado() {
        let xml = model_xml(&[cube()], "A & B");
        assert!(xml.contains("displaycolor=\"#C81E1EFF\""));
        assert!(xml.contains("A &amp; B"));
        assert!(xml.contains("<component objectid=\"2\"/>"));
    }

    #[test]
    fn cada_parte_tem_seu_filamento() {
        let empty = LayerMesh { color: [0, 0, 0], triangles: Vec::new() };
        let blue = LayerMesh { color: [0, 0, 255], ..cube() };
        let cfg = model_settings(&[cube(), empty, blue, cube()], "x");
        // A camada vazia (2) some; a azul vira o filamento 2; a 4ª é
        // vermelha de novo e volta a usar o filamento 1.
        assert!(cfg.contains("<part id=\"4\""));
        assert!(!cfg.contains("<part id=\"3\""));
        assert!(cfg.contains("<object id=\"6\">"));
        let key = "key=\"extruder\" value=\"";
        let extruders: Vec<&str> = cfg.split(key).skip(1).map(|rest| &rest[..1]).collect();
        assert_eq!(extruders, ["1", "1", "2", "1"]); // objeto, parte 1, 2, 3
    }
}

use anyhow::{ensure, Context, Result};
use gltf::mesh::Mode;
use nalgebra::{Matrix4, Vector4};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, path::Path};

pub type Triangle = [[f64; 3]; 3];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SceneStats {
    pub mesh_instances: usize,
    pub primitive_count: usize,
    pub vertex_count: usize,
    pub triangle_count: usize,
    pub has_skin: bool,
    pub has_morph_targets: bool,
    pub has_animation: bool,
}

#[derive(Debug, Clone)]
pub struct GlbScene {
    pub triangles: Vec<Triangle>,
    pub stats: SceneStats,
}

fn node_matrix(node: &gltf::Node<'_>) -> Matrix4<f64> {
    let source = node.transform().matrix();
    Matrix4::from_fn(|row, column| f64::from(source[column][row]))
}

fn transform_position(matrix: &Matrix4<f64>, position: [f32; 3]) -> Result<[f64; 3]> {
    let point = matrix * Vector4::new(
        f64::from(position[0]),
        f64::from(position[1]),
        f64::from(position[2]),
        1.0,
    );
    ensure!(point.iter().all(|value| value.is_finite()), "node transform produced non-finite coordinates");
    ensure!(point.w.abs() > 1.0e-12, "node transform produced a zero homogeneous coordinate");
    Ok([point.x / point.w, point.y / point.w, point.z / point.w])
}

fn triangulate(indices: &[u32], mode: Mode) -> Result<Vec<[u32; 3]>> {
    let mut triangles = Vec::new();
    match mode {
        Mode::Triangles => {
            let (triples, remainder) = indices.as_chunks::<3>();
            ensure!(remainder.is_empty(), "TRIANGLES index count must be divisible by 3");
            for tri in triples {
                triangles.push([tri[0], tri[1], tri[2]]);
            }
        }
        Mode::TriangleStrip => {
            for index in 0..indices.len().saturating_sub(2) {
                let tri = if index % 2 == 0 {
                    [indices[index], indices[index + 1], indices[index + 2]]
                } else {
                    [indices[index + 1], indices[index], indices[index + 2]]
                };
                if tri[0] != tri[1] && tri[1] != tri[2] && tri[0] != tri[2] {
                    triangles.push(tri);
                }
            }
        }
        Mode::TriangleFan => {
            if let Some(first) = indices.first().copied() {
                for index in 1..indices.len().saturating_sub(1) {
                    let tri = [first, indices[index], indices[index + 1]];
                    if tri[0] != tri[1] && tri[1] != tri[2] && tri[0] != tri[2] {
                        triangles.push(tri);
                    }
                }
            }
        }
        Mode::Points | Mode::Lines | Mode::LineLoop | Mode::LineStrip => {}
    }
    Ok(triangles)
}

fn visit_node(
    node: gltf::Node<'_>,
    parent_transform: &Matrix4<f64>,
    buffers: &[gltf::buffer::Data],
    visited: &mut HashSet<usize>,
    output: &mut GlbScene,
) -> Result<()> {
    ensure!(visited.insert(node.index()), "glTF node graph contains a repeated node or cycle");
    let world_transform = parent_transform * node_matrix(&node);
    ensure!(world_transform.iter().all(|value| value.is_finite()), "node world transform is non-finite");

    output.stats.has_skin |= node.skin().is_some();
    if let Some(mesh) = node.mesh() {
        output.stats.mesh_instances += 1;
        for primitive in mesh.primitives() {
            output.stats.primitive_count += 1;
            output.stats.has_morph_targets |= primitive.morph_targets().next().is_some();
            let reader = primitive.reader(|buffer| Some(buffers[buffer.index()].0.as_slice()));
            let positions: Vec<[f32; 3]> = reader.read_positions()
                .context("GLB primitive has no readable POSITION accessor")?
                .collect();
            ensure!(!positions.is_empty(), "GLB primitive POSITION accessor is empty");
            output.stats.vertex_count += positions.len();
            let indices: Vec<u32> = reader.read_indices()
                .map(|values| values.into_u32().collect())
                .unwrap_or_else(|| (0..positions.len() as u32).collect());
            ensure!(indices.iter().all(|index| (*index as usize) < positions.len()),
                "GLB primitive index exceeds POSITION accessor");
            for tri in triangulate(&indices, primitive.mode())? {
                let triangle = [
                    transform_position(&world_transform, positions[tri[0] as usize])?,
                    transform_position(&world_transform, positions[tri[1] as usize])?,
                    transform_position(&world_transform, positions[tri[2] as usize])?,
                ];
                output.triangles.push(triangle);
                output.stats.triangle_count += 1;
            }
        }
    }

    for child in node.children() {
        visit_node(child, &world_transform, buffers, visited, output)?;
    }
    Ok(())
}

/// Imports the active glTF scene as static world-space triangles.
/// Skinning and morph targets are detected but intentionally not evaluated in this static renderer.
pub fn load_glb_scene(path: &Path) -> Result<GlbScene> {
    let (document, buffers, _images) = gltf::import(path)
        .with_context(|| format!("import GLB/GLTF {}", path.display()))?;
    let mut output = GlbScene {
        triangles: Vec::new(),
        stats: SceneStats {
            has_animation: document.animations().next().is_some(),
            ..SceneStats::default()
        },
    };
    let scene = document.default_scene().or_else(|| document.scenes().next())
        .context("GLB/GLTF contains no scene")?;
    let identity = Matrix4::<f64>::identity();
    let mut visited = HashSet::new();
    for node in scene.nodes() {
        visit_node(node, &identity, &buffers, &mut visited, &mut output)?;
    }
    ensure!(!output.triangles.is_empty(), "active GLB scene contains no triangle primitives");
    Ok(output)
}

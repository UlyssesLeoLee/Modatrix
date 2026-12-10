use anyhow::{ensure, Context, Result};
use image::{GrayImage, Rgba, RgbaImage};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};
use uuid::Uuid;

use crate::{
    camera::{calibrate_pose, CalibrationInput, CalibrationReport},
    glb::{load_glb_scene, SceneStats},
    raster::rasterize_triangles,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SilhouetteMetrics {
    pub width: u32,
    pub height: u32,
    pub reference_threshold: u8,
    pub rendered_threshold: u8,
    pub intersection_over_union: f64,
    pub symmetric_chamfer_px: f64,
    pub reference_foreground_pixels: usize,
    pub rendered_foreground_pixels: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewManifest {
    pub schema_version: u32,
    pub bundle_id: String,
    pub source_glb_sha256: String,
    pub calibration: CalibrationReport,
    pub silhouette: SilhouetteMetrics,
    pub scene_stats: SceneStats,
    pub static_only: bool,
    pub limitations: Vec<String>,
    pub reference_file: String,
    pub rendered_file: String,
    pub overlay_file: String,
}

fn otsu_threshold(image: &GrayImage) -> u8 {
    let mut histogram = [0u64; 256];
    for pixel in image.pixels() {
        histogram[pixel[0] as usize] += 1;
    }
    let total = u64::from(image.width()) * u64::from(image.height());
    if total == 0 { return 127; }
    let sum_total: f64 = histogram.iter().enumerate()
        .map(|(value, count)| value as f64 * *count as f64).sum();
    let mut background_weight = 0u64;
    let mut background_sum = 0.0;
    let mut best_variance = -1.0;
    let mut threshold = 127u8;
    for (value, count) in histogram.iter().enumerate() {
        background_weight += count;
        if background_weight == 0 { continue; }
        let foreground_weight = total - background_weight;
        if foreground_weight == 0 { break; }
        background_sum += value as f64 * *count as f64;
        let mean_background = background_sum / background_weight as f64;
        let mean_foreground = (sum_total - background_sum) / foreground_weight as f64;
        let variance = background_weight as f64 * foreground_weight as f64
            * (mean_background - mean_foreground).powi(2);
        if variance > best_variance {
            best_variance = variance;
            threshold = value as u8;
        }
    }
    threshold
}

fn mask(image: &GrayImage, threshold: u8) -> Vec<bool> {
    image.pixels().map(|pixel| pixel[0] > threshold).collect()
}

fn boundary(mask: &[bool], width: usize, height: usize) -> Vec<bool> {
    let mut output = vec![false; mask.len()];
    for y in 0..height {
        for x in 0..width {
            let index = y * width + x;
            if !mask[index] { continue; }
            let neighbors = [
                (x as isize - 1, y as isize),
                (x as isize + 1, y as isize),
                (x as isize, y as isize - 1),
                (x as isize, y as isize + 1),
            ];
            output[index] = neighbors.iter().any(|(nx, ny)| {
                *nx < 0 || *ny < 0 || *nx >= width as isize || *ny >= height as isize
                    || !mask[*ny as usize * width + *nx as usize]
            });
        }
    }
    output
}

fn distance_transform(edge: &[bool], width: usize, height: usize) -> Vec<f32> {
    let infinity = f32::INFINITY;
    let diagonal = std::f32::consts::SQRT_2;
    let mut distance: Vec<f32> = edge.iter().map(|is_edge| if *is_edge { 0.0 } else { infinity }).collect();
    for y in 0..height {
        for x in 0..width {
            let index = y * width + x;
            let mut best = distance[index];
            if x > 0 { best = best.min(distance[index - 1] + 1.0); }
            if y > 0 { best = best.min(distance[index - width] + 1.0); }
            if x > 0 && y > 0 { best = best.min(distance[index - width - 1] + diagonal); }
            if x + 1 < width && y > 0 { best = best.min(distance[index - width + 1] + diagonal); }
            distance[index] = best;
        }
    }
    for y in (0..height).rev() {
        for x in (0..width).rev() {
            let index = y * width + x;
            let mut best = distance[index];
            if x + 1 < width { best = best.min(distance[index + 1] + 1.0); }
            if y + 1 < height { best = best.min(distance[index + width] + 1.0); }
            if x + 1 < width && y + 1 < height { best = best.min(distance[index + width + 1] + diagonal); }
            if x > 0 && y + 1 < height { best = best.min(distance[index + width - 1] + diagonal); }
            distance[index] = best;
        }
    }
    distance
}

fn mean_boundary_distance(source: &[bool], target_distance: &[f32]) -> f64 {
    let mut sum = 0.0f64;
    let mut count = 0usize;
    for (index, is_edge) in source.iter().enumerate() {
        if *is_edge && target_distance[index].is_finite() {
            sum += f64::from(target_distance[index]);
            count += 1;
        }
    }
    if count == 0 { 0.0 } else { sum / count as f64 }
}

pub fn analyze_silhouettes(reference: &GrayImage, rendered: &GrayImage) -> Result<(SilhouetteMetrics, RgbaImage)> {
    ensure!(reference.dimensions() == rendered.dimensions(), "reference and render dimensions differ");
    let width = reference.width() as usize;
    let height = reference.height() as usize;
    ensure!(width > 0 && height > 0, "review images must be non-empty");
    let reference_threshold = otsu_threshold(reference);
    let rendered_threshold = otsu_threshold(rendered);
    let reference_mask = mask(reference, reference_threshold);
    let rendered_mask = mask(rendered, rendered_threshold);
    let mut intersection = 0usize;
    let mut union = 0usize;
    let mut reference_count = 0usize;
    let mut rendered_count = 0usize;
    for index in 0..reference_mask.len() {
        if reference_mask[index] { reference_count += 1; }
        if rendered_mask[index] { rendered_count += 1; }
        if reference_mask[index] && rendered_mask[index] { intersection += 1; }
        if reference_mask[index] || rendered_mask[index] { union += 1; }
    }
    let iou = if union == 0 { 1.0 } else { intersection as f64 / union as f64 };
    let reference_edge = boundary(&reference_mask, width, height);
    let rendered_edge = boundary(&rendered_mask, width, height);
    let reference_to_render = mean_boundary_distance(&reference_edge, &distance_transform(&rendered_edge, width, height));
    let render_to_reference = mean_boundary_distance(&rendered_edge, &distance_transform(&reference_edge, width, height));
    let chamfer = (reference_to_render + render_to_reference) * 0.5;

    let mut overlay = RgbaImage::new(width as u32, height as u32);
    for y in 0..height {
        for x in 0..width {
            let index = y * width + x;
            let pixel = match (reference_mask[index], rendered_mask[index]) {
                (true, true) => Rgba([255, 255, 255, 190]),
                (true, false) => Rgba([255, 48, 48, 210]),
                (false, true) => Rgba([48, 255, 96, 210]),
                (false, false) => Rgba([0, 0, 0, 0]),
            };
            overlay.put_pixel(x as u32, y as u32, pixel);
        }
    }
    Ok((SilhouetteMetrics {
        width: width as u32,
        height: height as u32,
        reference_threshold,
        rendered_threshold,
        intersection_over_union: iou,
        symmetric_chamfer_px: chamfer,
        reference_foreground_pixels: reference_count,
        rendered_foreground_pixels: rendered_count,
    }, overlay))
}

fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension(format!("tmp-{}", Uuid::new_v4()));
    fs::write(&temporary, bytes)?;
    #[cfg(windows)]
    if path.exists() { fs::remove_file(path)?; }
    if let Err(error) = fs::rename(&temporary, path) {
        let _ = fs::remove_file(&temporary);
        return Err(error.into());
    }
    Ok(())
}

/// Executes a reproducible single-camera static review and writes a ChatGPT-ready image bundle.
pub fn run_review(
    model_path: &Path,
    reference_path: &Path,
    calibration_path: &Path,
    output_dir: &Path,
) -> Result<ReviewManifest> {
    let calibration_input: CalibrationInput = serde_json::from_slice(
        &fs::read(calibration_path).with_context(|| format!("read calibration {}", calibration_path.display()))?
    )?;
    let calibration = calibrate_pose(&calibration_input)?;
    let source_glb = fs::read(model_path).with_context(|| format!("read model {}", model_path.display()))?;
    let scene = load_glb_scene(model_path)?;
    let (rendered, _depth) = rasterize_triangles(&scene.triangles, &calibration.camera);
    let reference: GrayImage = image::open(reference_path)?.to_luma8();
    ensure!(reference.dimensions() == rendered.dimensions(), "reference dimensions must match calibrated camera dimensions");
    let (silhouette, overlay) = analyze_silhouettes(&reference, &rendered)?;

    let mut limitations = Vec::new();
    if scene.stats.has_skin {
        limitations.push("Static base geometry only: skinning was detected but not evaluated.".to_string());
    }
    if scene.stats.has_morph_targets {
        limitations.push("Static base geometry only: morph targets were detected but not evaluated.".to_string());
    }
    if scene.stats.has_animation {
        limitations.push("Static base geometry only: animation clips were detected but not evaluated.".to_string());
    }
    if limitations.is_empty() {
        limitations.push("Static geometry only: cloth, groom, physics and animation are not evaluated.".to_string());
    }

    let manifest = ReviewManifest {
        schema_version: 1,
        bundle_id: Uuid::new_v4().to_string(),
        source_glb_sha256: sha256(&source_glb),
        calibration,
        silhouette,
        scene_stats: scene.stats,
        static_only: true,
        limitations,
        reference_file: "latest_reference.png".into(),
        rendered_file: "latest_rendered.png".into(),
        overlay_file: "latest_overlay.png".into(),
    };

    fs::create_dir_all(output_dir)?;
    reference.save(output_dir.join(&manifest.reference_file))?;
    rendered.save(output_dir.join(&manifest.rendered_file))?;
    overlay.save(output_dir.join(&manifest.overlay_file))?;
    atomic_write(&output_dir.join("latest.json"), &serde_json::to_vec_pretty(&manifest)?)?;
    Ok(manifest)
}

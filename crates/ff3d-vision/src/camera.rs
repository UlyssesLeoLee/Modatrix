use anyhow::{bail, ensure, Result};
use nalgebra::{DMatrix, DVector, UnitQuaternion, Vector3};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CameraModel {
    pub width: u32,
    pub height: u32,
    pub fx: f64,
    pub fy: f64,
    pub cx: f64,
    pub cy: f64,
    pub rvec: [f64; 3],
    pub tvec: [f64; 3],
    pub near: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Correspondence {
    pub id: String,
    pub world: [f64; 3],
    pub image: [f64; 2],
    pub confidence: f64,
    pub visible: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalibrationInput {
    pub camera: CameraModel,
    pub correspondences: Vec<Correspondence>,
    pub max_iterations: Option<usize>,
    pub huber_delta_px: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalibrationReport {
    pub camera: CameraModel,
    pub iterations: usize,
    pub rmse_before_px: f64,
    pub rmse_after_px: f64,
    pub valid_correspondences: usize,
    pub status: String,
}

impl CameraModel {
    pub fn validate(&self) -> Result<()> {
        ensure!(self.width > 0 && self.height > 0, "camera dimensions must be non-zero");
        ensure!(self.fx.is_finite() && self.fx > 0.0, "camera fx must be positive and finite");
        ensure!(self.fy.is_finite() && self.fy > 0.0, "camera fy must be positive and finite");
        ensure!(self.cx.is_finite() && self.cy.is_finite(), "camera principal point must be finite");
        ensure!(self.rvec.iter().chain(self.tvec.iter()).all(|v| v.is_finite()), "camera extrinsics must be finite");
        ensure!(self.near.is_finite() && self.near > 0.0, "camera near plane must be positive and finite");
        Ok(())
    }
}

pub fn world_to_camera(camera: &CameraModel, world: [f64; 3]) -> Option<[f64; 3]> {
    if camera.validate().is_err() || !world.iter().all(|v| v.is_finite()) {
        return None;
    }
    let rotation = UnitQuaternion::from_scaled_axis(Vector3::new(
        camera.rvec[0], camera.rvec[1], camera.rvec[2],
    ));
    let point = rotation.transform_vector(&Vector3::new(world[0], world[1], world[2]))
        + Vector3::new(camera.tvec[0], camera.tvec[1], camera.tvec[2]);
    if !point.iter().all(|v| v.is_finite()) { return None; }
    Some([point.x, point.y, point.z])
}

pub fn project(camera: &CameraModel, world: [f64; 3]) -> Option<[f64; 2]> {
    let point = world_to_camera(camera, world)?;
    if point[2] <= camera.near { return None; }
    let pixel = [
        camera.fx * point[0] / point[2] + camera.cx,
        camera.cy - camera.fy * point[1] / point[2],
    ];
    if pixel.iter().all(|v| v.is_finite()) { Some(pixel) } else { None }
}

fn valid_points(input: &CalibrationInput) -> Vec<&Correspondence> {
    input.correspondences.iter().filter(|point| {
        point.visible && point.confidence.is_finite() && point.confidence > 0.0
            && point.confidence <= 1.0
            && point.world.iter().all(|v| v.is_finite())
            && point.image.iter().all(|v| v.is_finite())
    }).collect()
}

pub fn reprojection_rmse(camera: &CameraModel, points: &[Correspondence]) -> Result<f64> {
    camera.validate()?;
    let valid: Vec<_> = points.iter().filter(|point| {
        point.visible && point.confidence > 0.0
            && point.world.iter().all(|v| v.is_finite())
            && point.image.iter().all(|v| v.is_finite())
    }).collect();
    ensure!(!valid.is_empty(), "no valid visible correspondences");
    let mut sum = 0.0;
    for point in &valid {
        let predicted = project(camera, point.world)
            .ok_or_else(|| anyhow::anyhow!("correspondence {} is behind the camera", point.id))?;
        let dx = predicted[0] - point.image[0];
        let dy = predicted[1] - point.image[1];
        sum += dx * dx + dy * dy;
    }
    Ok((sum / valid.len() as f64).sqrt())
}

fn parameters(camera: &CameraModel) -> [f64; 6] {
    [camera.rvec[0], camera.rvec[1], camera.rvec[2], camera.tvec[0], camera.tvec[1], camera.tvec[2]]
}

fn with_parameters(camera: &CameraModel, p: [f64; 6]) -> CameraModel {
    let mut output = camera.clone();
    output.rvec = [p[0], p[1], p[2]];
    output.tvec = [p[3], p[4], p[5]];
    output
}

/// Refines camera extrinsics only. Intrinsics must be calibrated independently.
pub fn calibrate_pose(input: &CalibrationInput) -> Result<CalibrationReport> {
    input.camera.validate()?;
    let points = valid_points(input);
    ensure!(points.len() >= 6, "pose refinement requires at least six valid 3D-2D correspondences");
    let before = reprojection_rmse(&input.camera, &input.correspondences)?;
    let mut camera = input.camera.clone();
    let mut p = parameters(&camera);
    let mut current_rmse = before;
    let mut damping = 1.0e-3;
    let huber = input.huber_delta_px.unwrap_or(3.0).max(0.1);
    let max_iterations = input.max_iterations.unwrap_or(30).clamp(1, 100);
    let mut iterations = 0;

    for iteration in 0..max_iterations {
        let rows = points.len() * 2;
        let mut jacobian = DMatrix::<f64>::zeros(rows, 6);
        let mut residual = DVector::<f64>::zeros(rows);
        let epsilon = 1.0e-6;
        for (index, point) in points.iter().enumerate() {
            let predicted = project(&camera, point.world)
                .ok_or_else(|| anyhow::anyhow!("point {} is behind camera", point.id))?;
            let error = [predicted[0] - point.image[0], predicted[1] - point.image[1]];
            let magnitude = (error[0] * error[0] + error[1] * error[1]).sqrt();
            let robust = if magnitude <= huber { 1.0 } else { huber / magnitude };
            let weight = (robust * point.confidence).sqrt();
            residual[2 * index] = error[0] * weight;
            residual[2 * index + 1] = error[1] * weight;
            for axis in 0..6 {
                let mut shifted = p;
                shifted[axis] += epsilon;
                let q = project(&with_parameters(&camera, shifted), point.world)
                    .ok_or_else(|| anyhow::anyhow!("finite-difference projection failed"))?;
                jacobian[(2 * index, axis)] = (q[0] - predicted[0]) / epsilon * weight;
                jacobian[(2 * index + 1, axis)] = (q[1] - predicted[1]) / epsilon * weight;
            }
        }
        let jt = jacobian.transpose();
        let normal = &jt * &jacobian + DMatrix::<f64>::identity(6, 6) * damping;
        let gradient = &jt * &residual;
        let step = normal.lu().solve(&(-gradient))
            .ok_or_else(|| anyhow::anyhow!("camera normal equation is singular"))?;
        let mut candidate = p;
        for axis in 0..6 { candidate[axis] += step[axis]; }
        if !candidate.iter().all(|v| v.is_finite()) { bail!("camera update is non-finite"); }
        let candidate_camera = with_parameters(&camera, candidate);
        let candidate_rmse = reprojection_rmse(&candidate_camera, &input.correspondences)?;
        iterations = iteration + 1;
        if candidate_rmse < current_rmse {
            p = candidate;
            camera = candidate_camera;
            current_rmse = candidate_rmse;
            damping = (damping * 0.5).max(1.0e-9);
            if step.norm() < 1.0e-9 { break; }
        } else {
            damping = (damping * 10.0).min(1.0e9);
            if damping >= 1.0e8 { break; }
        }
    }

    camera = with_parameters(&camera, p);
    let after = reprojection_rmse(&camera, &input.correspondences)?;
    Ok(CalibrationReport {
        camera,
        iterations,
        rmse_before_px: before,
        rmse_after_px: after,
        valid_correspondences: points.len(),
        status: if after + 1.0e-8 < before { "IMPROVED".into() } else { "NO_IMPROVEMENT".into() },
    })
}

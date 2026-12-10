use image::{GrayImage, ImageBuffer, Luma};
use crate::{camera::{world_to_camera, CameraModel}, glb::Triangle};

#[derive(Clone, Copy)]
struct CameraVertex {
    x: f64,
    y: f64,
    z: f64,
}

fn clip_near_plane(vertices: [CameraVertex; 3], near: f64) -> Vec<CameraVertex> {
    let polygon = vertices.to_vec();
    let mut output = Vec::with_capacity(4);
    for index in 0..polygon.len() {
        let current = polygon[index];
        let previous = polygon[(index + polygon.len() - 1) % polygon.len()];
        let current_inside = current.z >= near;
        let previous_inside = previous.z >= near;
        if current_inside != previous_inside {
            let denominator = current.z - previous.z;
            if denominator.abs() > 1.0e-15 {
                let t = (near - previous.z) / denominator;
                output.push(CameraVertex {
                    x: previous.x + (current.x - previous.x) * t,
                    y: previous.y + (current.y - previous.y) * t,
                    z: near,
                });
            }
        }
        if current_inside {
            output.push(current);
        }
    }
    output
}

fn project_camera_vertex(point: CameraVertex, camera: &CameraModel) -> [f64; 3] {
    [
        camera.fx * point.x / point.z + camera.cx,
        camera.cy - camera.fy * point.y / point.z,
        point.z,
    ]
}

fn rasterize_triangle(
    triangle: [[f64; 3]; 3],
    image: &mut GrayImage,
    depth: &mut [f32],
) {
    if !triangle.iter().flatten().all(|value| value.is_finite()) {
        return;
    }
    let width = image.width() as i32;
    let height = image.height() as i32;
    if width == 0 || height == 0 {
        return;
    }
    let min_x = triangle.iter().map(|point| point[0]).fold(f64::INFINITY, f64::min)
        .floor().max(0.0) as i32;
    let max_x = triangle.iter().map(|point| point[0]).fold(f64::NEG_INFINITY, f64::max)
        .ceil().min((width - 1) as f64) as i32;
    let min_y = triangle.iter().map(|point| point[1]).fold(f64::INFINITY, f64::min)
        .floor().max(0.0) as i32;
    let max_y = triangle.iter().map(|point| point[1]).fold(f64::NEG_INFINITY, f64::max)
        .ceil().min((height - 1) as f64) as i32;
    if min_x > max_x || min_y > max_y {
        return;
    }
    let [a, b, c] = triangle;
    let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    if !area.is_finite() || area.abs() < 1.0e-12 {
        return;
    }
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let px = f64::from(x) + 0.5;
            let py = f64::from(y) + 0.5;
            let w0 = ((b[0] - px) * (c[1] - py) - (b[1] - py) * (c[0] - px)) / area;
            let w1 = ((c[0] - px) * (a[1] - py) - (c[1] - py) * (a[0] - px)) / area;
            let w2 = 1.0 - w0 - w1;
            if w0 < -1.0e-9 || w1 < -1.0e-9 || w2 < -1.0e-9 {
                continue;
            }
            let inverse_depth = w0 / a[2] + w1 / b[2] + w2 / c[2];
            if !inverse_depth.is_finite() || inverse_depth <= 0.0 {
                continue;
            }
            let z = (1.0 / inverse_depth) as f32;
            let index = y as usize * width as usize + x as usize;
            if z < depth[index] {
                depth[index] = z;
                image.put_pixel(x as u32, y as u32, Luma([255]));
            }
        }
    }
}

/// CPU silhouette renderer with near-plane clipping and perspective-correct depth buffering.
/// Skinning, morph targets, animation, cloth and groom are not evaluated by this static renderer.
pub fn rasterize_triangles(
    triangles: &[Triangle],
    camera: &CameraModel,
) -> (GrayImage, Vec<f32>) {
    let mut image = ImageBuffer::from_pixel(camera.width, camera.height, Luma([0]));
    let mut depth = vec![f32::INFINITY; camera.width as usize * camera.height as usize];
    if camera.validate().is_err() {
        return (image, depth);
    }
    for triangle in triangles {
        let Some(a) = world_to_camera(camera, triangle[0]) else { continue; };
        let Some(b) = world_to_camera(camera, triangle[1]) else { continue; };
        let Some(c) = world_to_camera(camera, triangle[2]) else { continue; };
        let clipped = clip_near_plane([
            CameraVertex { x: a[0], y: a[1], z: a[2] },
            CameraVertex { x: b[0], y: b[1], z: b[2] },
            CameraVertex { x: c[0], y: c[1], z: c[2] },
        ], camera.near);
        if clipped.len() < 3 {
            continue;
        }
        let projected: Vec<[f64; 3]> = clipped.into_iter()
            .map(|point| project_camera_vertex(point, camera)).collect();
        for index in 1..projected.len() - 1 {
            rasterize_triangle([projected[0], projected[index], projected[index + 1]], &mut image, &mut depth);
        }
    }
    (image, depth)
}

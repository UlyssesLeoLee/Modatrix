use ff3d_vision::{
    camera::{project, CameraModel, CalibrationInput, Correspondence},
    glb::load_glb_scene,
    raster::rasterize_triangles,
    review::analyze_silhouettes,
};
use image::{GrayImage, Luma};
use serde_json::json;
use std::{fs, path::PathBuf, process::Command};
use uuid::Uuid;

fn camera() -> CameraModel {
    CameraModel {
        width: 64,
        height: 64,
        fx: 30.0,
        fy: 30.0,
        cx: 32.0,
        cy: 32.0,
        rvec: [0.0; 3],
        tvec: [0.0; 3],
        near: 0.1,
    }
}

fn tiny_glb() -> Vec<u8> {
    let positions: [[f32; 3]; 3] = [
        [-1.0, -1.0, 2.0],
        [1.0, -1.0, 2.0],
        [0.0, 1.0, 2.0],
    ];
    let indices: [u16; 3] = [0, 1, 2];
    let mut bin = Vec::new();
    for point in positions {
        for value in point {
            bin.extend_from_slice(&value.to_le_bytes());
        }
    }
    for index in indices {
        bin.extend_from_slice(&index.to_le_bytes());
    }
    let json = json!({
        "asset": {"version":"2.0","generator":"MODATRIX E2E fixture"},
        "buffers": [{"byteLength":42}],
        "bufferViews": [
            {"buffer":0,"byteOffset":0,"byteLength":36,"target":34962},
            {"buffer":0,"byteOffset":36,"byteLength":6,"target":34963}
        ],
        "accessors": [
            {"bufferView":0,"componentType":5126,"count":3,"type":"VEC3",
             "min":[-1.0,-1.0,2.0],"max":[1.0,1.0,2.0]},
            {"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}
        ],
        "meshes": [{"primitives":[{"attributes":{"POSITION":0},"indices":1,"mode":4}]}],
        "nodes": [{"mesh":0}],
        "scenes": [{"nodes":[0]}],
        "scene": 0
    });
    let mut json_bytes = serde_json::to_vec(&json).unwrap();
    while json_bytes.len() % 4 != 0 { json_bytes.push(b' '); }
    while bin.len() % 4 != 0 { bin.push(0); }

    let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total_len);
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total_len as u32).to_le_bytes());
    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x4E4F534Au32.to_le_bytes());
    glb.extend_from_slice(&json_bytes);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x004E4942u32.to_le_bytes());
    glb.extend_from_slice(&bin);
    glb
}

fn workspace() -> PathBuf {
    let path = std::env::temp_dir().join(format!("modatrix-vision-e2e-{}", Uuid::new_v4()));
    fs::create_dir_all(&path).unwrap();
    path
}

fn calibration_input(camera: CameraModel) -> CalibrationInput {
    let world_points = [
        [-1.0, -1.0, 2.0],
        [1.0, -1.0, 2.0],
        [0.0, 1.0, 2.0],
        [-0.5, 0.0, 2.0],
        [0.5, 0.0, 2.0],
        [0.0, -0.25, 2.0],
    ];
    let correspondences = world_points.iter().enumerate().map(|(index, world)| {
        Correspondence {
            id: format!("p{index}"),
            world: *world,
            image: project(&camera, *world).unwrap(),
            confidence: 1.0,
            visible: true,
        }
    }).collect();
    CalibrationInput {
        camera,
        correspondences,
        max_iterations: Some(1),
        huber_delta_px: Some(3.0),
    }
}

#[test]
fn calibrated_projection_is_finite_and_respects_near_plane() {
    let camera = camera();
    assert_eq!(project(&camera, [0.0, 0.0, 2.0]), Some([32.0, 32.0]));
    assert!(project(&camera, [0.0, 0.0, 0.05]).is_none());
}

#[test]
fn silhouette_metrics_are_exact_for_identical_masks() {
    let mut reference = GrayImage::from_pixel(16, 16, Luma([0]));
    let mut rendered = GrayImage::from_pixel(16, 16, Luma([0]));
    for y in 4..12 {
        for x in 4..12 {
            reference.put_pixel(x, y, Luma([255]));
            rendered.put_pixel(x, y, Luma([255]));
        }
    }
    let (metrics, overlay) = analyze_silhouettes(&reference, &rendered).unwrap();
    assert!((metrics.intersection_over_union - 1.0).abs() < 1.0e-12);
    assert!(metrics.symmetric_chamfer_px.abs() < 1.0e-12);
    assert_eq!(overlay.dimensions(), (16, 16));
}

#[test]
fn glb_import_and_depth_buffered_render_work_on_real_binary_fixture() {
    let root = workspace();
    let model = root.join("tiny.glb");
    fs::write(&model, tiny_glb()).unwrap();
    let scene = load_glb_scene(&model).unwrap();
    assert_eq!(scene.stats.triangle_count, 1);
    assert_eq!(scene.stats.vertex_count, 3);
    let (rendered, depth) = rasterize_triangles(&scene.triangles, &camera());
    assert!(rendered.pixels().any(|pixel| pixel[0] == 255));
    assert!(depth.iter().any(|value| value.is_finite()));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn review_cli_creates_manifest_reference_render_and_overlay() {
    let root = workspace();
    let model = root.join("tiny.glb");
    let reference = root.join("reference.png");
    let calibration = root.join("calibration.json");
    let output = root.join("review");
    fs::write(&model, tiny_glb()).unwrap();

    let scene = load_glb_scene(&model).unwrap();
    let rendered = rasterize_triangles(&scene.triangles, &camera()).0;
    rendered.save(&reference).unwrap();
    fs::write(&calibration, serde_json::to_vec_pretty(&calibration_input(camera())).unwrap()).unwrap();

    let result = Command::new(std::env::var("CARGO_BIN_EXE_modatrix-vision").unwrap())
        .args(["review", "--model"])
        .arg(&model)
        .arg("--reference")
        .arg(&reference)
        .arg("--calibration")
        .arg(&calibration)
        .arg("--out")
        .arg(&output)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(output.join("latest.json")).unwrap()).unwrap();
    assert_eq!(manifest["static_only"], true);
    assert!(manifest["source_glb_sha256"].as_str().unwrap().len() == 64);
    assert!(output.join("latest_reference.png").exists());
    assert!(output.join("latest_rendered.png").exists());
    assert!(output.join("latest_overlay.png").exists());
    fs::remove_dir_all(root).unwrap();
}

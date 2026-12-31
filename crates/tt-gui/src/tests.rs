use std::collections::HashMap;
use std::fs;

use eframe::egui::{self, pos2, vec2, ColorImage, Context, ImageData, Rect, TextureId};
use tt_engine::{TorrentState, TorrentSummary};

use crate::app::{Screen, TurboApp};
use crate::theme::{format_bytes, format_eta, format_speed, Lang};

#[test]
fn formatters_and_version() {
    assert!(!crate::theme::APP_VERSION.is_empty());
    assert_eq!(format_bytes(0), "0 B");
    assert_eq!(format_bytes(1536), "1.50 KB");
    assert_eq!(format_speed(2 * 1024 * 1024), "2.00 MB/s");
    assert_eq!(format_eta(None, Lang::Pl), "∞");
    assert_eq!(format_eta(Some(0), Lang::Pl), "Gotowe");
    assert_eq!(format_eta(Some(125), Lang::En), "2m 05s");
}

fn demo_torrents() -> Vec<TorrentSummary> {
    vec![
        TorrentSummary {
            id: "a1".into(),
            info_hash: "0123456789abcdef0123456789abcdef01234567".into(),
            name: "Ubuntu 26.04 LTS Desktop amd64.iso".into(),
            state: TorrentState::Downloading,
            progress: 0.642,
            total_bytes: 5_200_000_000,
            downloaded_bytes: 3_338_400_000,
            uploaded_bytes: 620_000_000,
            download_bps: 48_500_000,
            upload_bps: 6_200_000,
            peak_download_bps: 64_100_000,
            seeds_connected: 42,
            peers_connected: 18,
            seeds_known: 210,
            leechers_known: 55,
            completed_known: 1200,
            eta_seconds: Some(38),
            ratio: 0.19,
            in_flight_requests: 120,
            disk_queue_depth: 2,
            endgame: false,
            sequential: false,
            download_dir: "C:\\Downloads\\TurboTorrent".into(),
            added_at_unix: 1700000000,
            error_message: None,
            queue_position: 0,
            max_download_kbps: 0,
            max_upload_kbps: 0,
            ratio_limit: None,
            seeding_time_limit_mins: None,
            seeded_seconds: 0,
            super_seeding: false,
            category: "Linux".into(),
            tags: vec![],
        },
        TorrentSummary {
            id: "b2".into(),
            info_hash: "fedcba9876543210fedcba9876543210fedcba98".into(),
            name: "Blender 5.0 Open Movie - Assets.tar.zst".into(),
            state: TorrentState::Seeding,
            progress: 1.0,
            total_bytes: 1_900_000_000,
            downloaded_bytes: 1_900_000_000,
            uploaded_bytes: 3_420_000_000,
            download_bps: 0,
            upload_bps: 12_400_000,
            peak_download_bps: 31_000_000,
            seeds_connected: 4,
            peers_connected: 9,
            seeds_known: 18,
            leechers_known: 7,
            completed_known: 410,
            eta_seconds: Some(0),
            ratio: 1.80,
            in_flight_requests: 0,
            disk_queue_depth: 0,
            endgame: false,
            sequential: false,
            download_dir: "C:\\Downloads\\TurboTorrent".into(),
            added_at_unix: 1700000100,
            error_message: None,
            queue_position: 1,
            max_download_kbps: 0,
            max_upload_kbps: 0,
            ratio_limit: None,
            seeding_time_limit_mins: None,
            seeded_seconds: 3600,
            super_seeding: false,
            category: "Grafika".into(),
            tags: vec![],
        },
    ]
}

fn sample(img: &ColorImage, uv: egui::Pos2) -> [f32; 4] {
    let [w, h] = img.size;
    let x = (uv.x * w as f32 - 0.5).clamp(0.0, w as f32 - 1.0);
    let y = (uv.y * h as f32 - 0.5).clamp(0.0, h as f32 - 1.0);
    let (ix, iy) = (x as usize, y as usize);
    let (dx, dy) = (x.fract(), y.fract());
    let mut ret = [0.0_f32; 4];
    for (i, j, k) in [
        (ix, iy, (1.0 - dx) * (1.0 - dy)),
        (ix + 1, iy, dx * (1.0 - dy)),
        (ix, iy + 1, (1.0 - dx) * dy),
        (ix + 1, iy + 1, dx * dy),
    ] {
        let p = img.pixels[j.min(h - 1) * w + i.min(w - 1)].to_array();
        for n in 0..4 {
            ret[n] += p[n] as f32 * k;
        }
    }
    ret
}

fn snapshot(w: usize, h: usize, name: &str, screen: Screen) {
    let ctx = Context::default();
    let mut app = TurboApp::new_headless(&ctx);
    app.engine_ready = true;
    app.dht_nodes = 148;
    app.listen_port = 51413;
    app.global_dl_bps = 48_500_000;
    app.global_ul_bps = 18_600_000;
    app.torrents = demo_torrents();
    for i in 0..40u64 {
        let wave = ((i as f32 * 0.35).sin() * 0.35 + 0.65) as f64;
        app.speed_history.push_back((
            (55_000_000.0 * wave) as u64,
            (18_000_000.0 * (1.1 - wave * 0.4)) as u64,
        ));
    }
    app.screen = screen;

    let mut images = HashMap::<TextureId, ColorImage>::new();
    let mut list = Vec::new();
    for step in 0..5 {
        let mut events = Vec::new();
        if name == "tt_settings_bottom" && step == 1 {
            events.push(egui::Event::PointerMoved(pos2(
                w as f32 * 0.5,
                h as f32 * 0.5,
            )));
            events.push(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, -700.0),
                modifiers: Default::default(),
            });
        }
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                pos2(0.0, 0.0),
                vec2(w as f32, h as f32),
            )),
            events,
            ..Default::default()
        };
        let out = ctx.run(input, |ctx| app.frame(ctx));
        list = ctx.tessellate(out.shapes, out.pixels_per_point);
        for (id, d) in out.textures_delta.set {
            let patch = match d.image {
                ImageData::Color(c) => (*c).clone(),
                ImageData::Font(f) => ColorImage {
                    size: f.size,
                    pixels: f.srgba_pixels(None).collect(),
                },
            };
            if let Some([x, y]) = d.pos {
                let dst = images.get_mut(&id).unwrap();
                for j in 0..patch.size[1] {
                    for i in 0..patch.size[0] {
                        dst[(x + i, y + j)] = patch[(i, j)];
                    }
                }
            } else {
                images.insert(id, patch);
            }
        }
    }

    let mut buf = vec![0u8; w * h * 3];
    for primitive in list {
        let clip = primitive.clip_rect;
        let egui::epaint::Primitive::Mesh(mesh) = primitive.primitive else {
            continue;
        };
        let tex = &images[&mesh.texture_id];
        for tri in mesh.indices.chunks_exact(3) {
            let a = mesh.vertices[tri[0] as usize];
            let b = mesh.vertices[tri[1] as usize];
            let c = mesh.vertices[tri[2] as usize];
            let bounds = Rect::from_two_pos(a.pos, b.pos)
                .union(Rect::from_two_pos(a.pos, c.pos))
                .intersect(clip);
            let v = b.pos - a.pos;
            let u = c.pos - a.pos;
            let cross = |v: egui::Vec2, u: egui::Vec2| v.x * u.y - v.y * u.x;
            let area = cross(v, u);
            if area.abs() < 0.0001 {
                continue;
            }
            for y in bounds.top().max(0.0) as usize..(bounds.bottom().ceil() as usize).min(h) {
                for x in bounds.left().max(0.0) as usize..(bounds.right().ceil() as usize).min(w) {
                    let z = pos2(x as f32 + 0.50011, y as f32 + 0.50037) - a.pos;
                    let j = cross(z, u) / area;
                    let k = cross(v, z) / area;
                    let i = 1.0 - j - k;
                    if i.min(j).min(k) < 0.0 {
                        continue;
                    }
                    let uv = a.uv + (b.uv - a.uv) * j + (c.uv - a.uv) * k;
                    let mut color = sample(tex, uv);
                    for n in 0..4 {
                        color[n] *=
                            (i * a.color[n] as f32 + j * b.color[n] as f32 + k * c.color[n] as f32)
                                / 255.0;
                    }
                    for n in 0..3 {
                        let o = (y * w + x) * 3 + n;
                        buf[o] =
                            (color[n] + buf[o] as f32 * (1.0 - color[3] / 255.0)).round() as u8;
                    }
                }
            }
        }
    }
    fs::create_dir_all("target/proof").unwrap();
    image::save_buffer(
        format!("target/proof/{name}.png"),
        &buf,
        w as u32,
        h as u32,
        image::ColorType::Rgb8,
    )
    .unwrap();
}

#[test]
#[ignore]
fn preview() {
    snapshot(1240, 800, "tt_transfers", Screen::Transfers);
    snapshot(1240, 800, "tt_settings", Screen::Settings);
    snapshot(1240, 800, "tt_settings_bottom", Screen::Settings);
    snapshot(960, 640, "tt_settings_narrow", Screen::Settings);
    snapshot(1240, 800, "tt_search", Screen::Search);
    snapshot(1240, 800, "tt_logs", Screen::Diagnostics);
}

#[test]
fn input_queue_preserves_order_and_active_dialog() {
    use crate::app::Popup;
    let ctx = Context::default();
    let mut app = TurboApp::new_headless(&ctx);
    app.queue_inputs([" a.torrent ", "b.torrent", "", "a.torrent"].map(String::from));
    app.next_input();
    assert!(app.popup.is_none());
    app.engine_ready = true;
    app.next_input();
    let first = app.preview_id;
    app.queue_inputs(["b.torrent", "a.torrent", "c.torrent"].map(String::from));
    app.next_input();
    for name in ["a.torrent", "b.torrent", "c.torrent"] {
        let Some(Popup::Add(m)) = app.popup.take() else {
            panic!("missing dialog")
        };
        assert_eq!(m.magnet_or_path, name);
        app.next_input();
    }
    assert!(app.popup.is_none());
    assert_ne!(first, app.preview_id);
}

#[test]
fn pasted_magnets_are_confirmed_individually() {
    use crate::app::Popup;
    let ctx = Context::default();
    let mut app = TurboApp::new_headless(&ctx);
    app.engine_ready = true;
    let a = "magnet:?xt=urn:btih:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    let b = "magnet:?xt=urn:btih:BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB";
    let input = egui::RawInput {
        events: vec![egui::Event::Paste(format!("{a}\r\ninvalid\n{a}\n{b}"))],
        ..Default::default()
    };
    let _ = ctx.run(input, |ctx| app.frame(ctx));
    let Some(Popup::Add(m)) = app.popup.take() else {
        panic!("missing dialog")
    };
    assert_eq!(m.magnet_or_path, a);
    assert_eq!(app.pending_inputs.len(), 1);
    assert_eq!(app.pending_inputs.front().unwrap(), b);
}

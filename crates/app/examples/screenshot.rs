//! Renders the app's window to an image without a screen, from a scene file:
//! `cargo run -p interceptly --example screenshot -- scene.json out.ppm`
//!
//! The scene holds the request list and detail panel as the app would show them
//! (`site/screenshot/scene.py` makes one from a running copy of the app over MCP),
//! so the picture is the real window drawn by the real UI code.

use std::rc::Rc;

use serde::Deserialize;
use slint::Rgb8Pixel;
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, ModelRc, PhysicalSize, VecModel};

slint::include_modules!();

#[derive(Deserialize)]
struct Scene {
    width: u32,
    height: u32,
    scale: f32,
    listen: String,
    rows: Vec<Row>,
    selected: i32,
    #[serde(default = "shown")]
    sidebar: bool,
    detail: Detail,
    domains: Vec<Domain>,
}

#[derive(Deserialize)]
struct Row {
    id: i32,
    tag: String,
    method: String,
    status: String,
    status_kind: i32,
    source: String,
    host: String,
    path: String,
    duration: String,
    size: String,
}

#[derive(Deserialize)]
struct Detail {
    title: String,
    summary: String,
    request_headers: String,
    response_headers: String,
    request_body: String,
    response_body: String,
}

#[derive(Deserialize)]
struct Domain {
    kind: i32,
    label: String,
    count: i32,
    pinned: bool,
    decrypted: bool,
    selected: bool,
}

fn shown() -> bool {
    true
}

struct Headless(Rc<MinimalSoftwareWindow>);

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(scene), Some(out)) = (args.next(), args.next()) else {
        eprintln!("usage: screenshot <scene.json> <out.ppm>");
        std::process::exit(2);
    };
    let scene: Scene =
        serde_json::from_str(&std::fs::read_to_string(scene).expect("scene file")).expect("scene");

    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(window.clone()))).expect("platform");
    let ui = AppWindow::new().expect("window");
    window.dispatch_event(WindowEvent::ScaleFactorChanged {
        scale_factor: scene.scale,
    });
    window.set_size(PhysicalSize::new(scene.width, scene.height));

    let rows: Vec<RequestRow> = scene
        .rows
        .into_iter()
        .map(|r| RequestRow {
            id: r.id,
            tag: r.tag.into(),
            method: r.method.into(),
            status: r.status.into(),
            status_kind: r.status_kind,
            source: r.source.into(),
            host: r.host.into(),
            path: r.path.into(),
            duration: r.duration.into(),
            size: r.size.into(),
        })
        .collect();
    let total = rows.len() as i32;
    ui.set_rows(ModelRc::new(VecModel::from(rows)));
    ui.set_total_count(total);
    ui.set_listen_address(scene.listen.into());
    ui.set_ca_path("~/Library/Application Support/interceptly/root-ca.pem".into());
    ui.set_app_version(env!("INTERCEPTLY_VERSION").into());
    ui.set_selected_index(scene.selected);
    ui.set_sidebar_visible(scene.sidebar);
    let d = scene.detail;
    ui.set_detail_title(d.title.into());
    ui.set_detail_summary(d.summary.into());
    ui.set_detail_request_headers(d.request_headers.into());
    ui.set_detail_response_headers(d.response_headers.into());
    ui.set_detail_request_body(d.request_body.into());
    ui.set_detail_response_body(d.response_body.into());
    let domains: Vec<DomainRow> = scene
        .domains
        .into_iter()
        .map(|d| DomainRow {
            kind: d.kind,
            label: d.label.into(),
            count: d.count,
            pinned: d.pinned,
            decrypted: d.decrypted,
            selected: d.selected,
        })
        .collect();
    ui.set_domain_rows(ModelRc::new(VecModel::from(domains)));
    ui.show().expect("show");

    let (w, h) = (scene.width as usize, scene.height as usize);
    let mut pixels = vec![Rgb8Pixel::default(); w * h];
    // Layout settles over a couple of frames.
    for _ in 0..3 {
        slint::platform::update_timers_and_animations();
        window.request_redraw();
        window.draw_if_needed(|renderer| {
            renderer.render(&mut pixels, w);
        });
    }
    let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
    for p in &pixels {
        ppm.extend_from_slice(&[p.r, p.g, p.b]);
    }
    std::fs::write(out, ppm).expect("write image");
}

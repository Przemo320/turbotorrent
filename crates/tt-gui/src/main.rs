#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod backend;
#[cfg(test)]
mod tests;
mod theme;
mod views;
mod win_chrome;

use std::path::PathBuf;

use eframe::egui;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tt_engine::push_log;

struct EngineLogLayer;

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for EngineLogLayer {
    fn on_event(
        &self,
        event: &tracing::Event<'_>,
        _ctx: tracing_subscriber::layer::Context<'_, S>,
    ) {
        #[derive(Default)]
        struct MsgVisitor(String);
        impl tracing::field::Visit for MsgVisitor {
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                if field.name() == "message" {
                    self.0 = format!("{value:?}");
                } else if self.0.is_empty() {
                    self.0 = format!("{}={value:?}", field.name());
                } else {
                    self.0.push_str(&format!(" {}={value:?}", field.name()));
                }
            }
        }
        let mut visitor = MsgVisitor::default();
        event.record(&mut visitor);
        let meta = event.metadata();
        push_log(meta.level().as_str(), meta.target(), visitor.0);
    }
}

fn parse_args() -> (Option<PathBuf>, bool, Vec<String>) {
    let mut config_dir = None;
    let mut minimized = false;
    let mut open_inputs = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--minimized" => minimized = true,
            "--config-dir" => {
                if let Some(p) = args.next() {
                    config_dir = Some(PathBuf::from(p));
                }
            }
            other => {
                if !other.starts_with("--") && !other.trim().is_empty() {
                    open_inputs.push(other.to_string());
                }
            }
        }
    }
    (config_dir, minimized, open_inputs)
}

fn main() -> eframe::Result {
    win_chrome::cleanup_old_exe();
    let env_filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    let _ = tracing_subscriber::registry()
        .with(env_filter)
        .with(EngineLogLayer)
        .try_init();

    let (config_dir, start_minimized, open_inputs) = parse_args();
    let (rgba, iw, ih) = theme::load_icon_rgba(128);
    let viewport = egui::ViewportBuilder::default()
        .with_inner_size([1240.0, 800.0])
        .with_min_inner_size([960.0, 640.0])
        .with_decorations(false)
        .with_visible(!start_minimized)
        .with_icon(egui::IconData {
            rgba,
            width: iw,
            height: ih,
        });

    let opts = eframe::NativeOptions {
        viewport,
        centered: true,
        ..Default::default()
    };

    eframe::run_native(
        "TurboTorrent",
        opts,
        Box::new(move |cc| {
            Ok(Box::new(app::TurboApp::new_live(
                &cc.egui_ctx,
                config_dir,
                open_inputs,
            )))
        }),
    )
}

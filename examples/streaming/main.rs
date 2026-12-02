//! Text that arrives a few characters at a time, as a reply from a language model does.
//!
//! The label keeps one id while the text grows, so that it reuses its caches. `.heal(true)` closes the open
//! markdown of the incomplete text, and `.map_job()` fades in the newest words. `fade.rs` has the map.
//!
//! ```sh
//! cargo run --example streaming
//! ```

use eframe::egui;
use egui_markdown::MarkdownLabel;
use fade::{fade_in_newest, FADE_CHARS};

mod fade;

const REPLY: &str = include_str!("../markdown/streaming.md");
const CHARS_PER_SECOND: f64 = 200.0;

fn main() -> eframe::Result {
  env_logger::init(); // Log to stderr (if you run with `RUST_LOG=debug`).

  let options = eframe::NativeOptions {
    viewport: egui::ViewportBuilder::default().with_inner_size([700.0, 700.0]),
    ..Default::default()
  };

  let mut start_time = 0.0;

  eframe::run_ui_native("egui_markdown: streaming", options, move |ui, _frame| {
    let now = ui.input(|i| i.time);
    let chars = ((now - start_time) * CHARS_PER_SECOND) as usize;
    let end = REPLY.char_indices().nth(chars).map_or(REPLY.len(), |(i, _)| i);
    let streaming = end < REPLY.len();
    // The fade goes on after the last character, until that character shows in full.
    let ahead = chars.saturating_sub(REPLY.chars().count());
    let fading = ahead < FADE_CHARS;
    if fading {
      ui.request_repaint();
    }

    egui::Panel::top("controls").show(ui, |ui| {
      ui.horizontal(|ui| {
        if ui.button("Restart").clicked() {
          start_time = now;
        }
        ui.label(format!("{end} of {} bytes", REPLY.len()));
      });
    });

    egui::CentralPanel::default().show(ui, |ui| {
      egui::ScrollArea::vertical().stick_to_bottom(true).show(ui, |ui| {
        MarkdownLabel::new(ui.make_persistent_id("reply"), &REPLY[..end])
          .heal(streaming)
          .map_job(fading.then_some(|_: &egui::Context, job| fade_in_newest(job, ahead)))
          .show(ui);
      });
    });
  })
}

//! Code blocks: a Copy button and the language on each block, shown always or on hover, horizontal scrolling,
//! and a syntect theme for dark mode and one for light mode.
//!
//! The themes come from `syntect`, so the example needs the `syntax_highlighting` feature. A copy of the example
//! in your own crate needs `syntect = "5"` in its `Cargo.toml`.
//!
//! ```sh
//! cargo run --example code_blocks
//! ```

use eframe::egui;
use egui_markdown::MarkdownLabel;
use syntect::highlighting::ThemeSet;

const MARKDOWN: &str = include_str!("markdown/code_blocks.md");

fn main() -> eframe::Result {
  env_logger::init(); // Log to stderr (if you run with `RUST_LOG=debug`).

  let options = eframe::NativeOptions {
    viewport: egui::ViewportBuilder::default().with_inner_size([600.0, 600.0]),
    ..Default::default()
  };

  eframe::run_native(
    "egui_markdown: code blocks",
    options,
    Box::new(|cc| {
      // Install the themes once. Each label uses the theme for the current dark mode.
      let mut themes = ThemeSet::load_defaults().themes;
      let dark = themes.remove("Solarized (dark)").expect("syntect has this theme");
      let light = themes.remove("Solarized (light)").expect("syntect has this theme");
      egui_markdown::set_code_themes(&cc.egui_ctx, dark, light);
      Ok(Box::new(App { scroll: true, buttons_on_hover: false }))
    }),
  )
}

struct App {
  scroll: bool,
  buttons_on_hover: bool,
}

impl eframe::App for App {
  fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
    egui::Panel::top("options").show(ui, |ui| {
      ui.horizontal(|ui| {
        egui::widgets::global_theme_preference_buttons(ui);
        ui.separator();
        ui.checkbox(&mut self.scroll, "Scroll code blocks");
        ui.checkbox(&mut self.buttons_on_hover, "Show the buttons on hover");
      });
    });

    egui::CentralPanel::default().show(ui, |ui| {
      egui::ScrollArea::vertical().show(ui, |ui| {
        MarkdownLabel::new(ui.make_persistent_id("md"), MARKDOWN)
          .code_block_buttons(&code_block_buttons)
          .code_block_buttons_on_hover(self.buttons_on_hover)
          .scroll_code_blocks(self.scroll)
          .show(ui);
      });
    });
  }
}

/// Add the buttons of one code block. The label lays them out from right to left, over the top right
/// corner of the block.
fn code_block_buttons(ui: &mut egui::Ui, code: &str, language: &str) {
  if ui.button("Copy").clicked() {
    ui.ctx().copy_text(code.to_owned());
  }
  if !language.is_empty() {
    ui.weak(language);
  }
}

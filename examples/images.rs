//! Images from URLs. The `images` feature renders them through the `egui_extras` image loaders.
//!
//! A `LinkHandler` chooses with `load_image` whether the label loads each image, or shows a link to it or its
//! alt text instead, as an app that shows untrusted text does.
//!
//! ```sh
//! cargo run --example images --features images
//! ```

use eframe::egui;
use egui_markdown::{ImageLoad, LinkHandler, MarkdownLabel};

const MARKDOWN: &str = include_str!("markdown/images.md");

fn main() -> eframe::Result {
  env_logger::init(); // Log to stderr (if you run with `RUST_LOG=debug`).

  let options = eframe::NativeOptions {
    viewport: egui::ViewportBuilder::default().with_inner_size([600.0, 700.0]),
    ..Default::default()
  };

  eframe::run_native(
    "egui_markdown: images",
    options,
    Box::new(|cc| {
      // Install the image loaders once, at startup.
      egui_extras::install_image_loaders(&cc.egui_ctx);
      Ok(Box::new(App { images: Images(ImageLoad::Load) }))
    }),
  )
}

struct App {
  images: Images,
}

impl eframe::App for App {
  fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
    egui::Panel::top("options").show(ui, |ui| {
      ui.horizontal(|ui| {
        ui.label("Images:");
        ui.radio_value(&mut self.images.0, ImageLoad::Load, "Load");
        ui.radio_value(&mut self.images.0, ImageLoad::Link, "Link");
        ui.radio_value(&mut self.images.0, ImageLoad::Text, "Text");
      });
    });

    egui::CentralPanel::default().show(ui, |ui| {
      egui::ScrollArea::vertical().show(ui, |ui| {
        MarkdownLabel::new(ui.make_persistent_id("md"), MARKDOWN).link_handler(&self.images).show(ui);
      });
    });
  }
}

/// Gives the same answer for each image URL.
struct Images(ImageLoad);

impl LinkHandler for Images {
  fn load_image(&self, _url: &str) -> ImageLoad {
    self.0
  }

  // The label caches its layout with the answers of `load_image`, so a new answer needs a new id. The id of
  // `ImageLoad::Load` is 0, as for the default handler, which loads each image.
  fn id(&self) -> u64 {
    match self.0 {
      ImageLoad::Load => 0,
      ImageLoad::Link => 1,
      _ => 2,
    }
  }
}

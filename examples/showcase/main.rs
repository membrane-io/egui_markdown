//! Every markdown construct that the crate renders, in one document, with a control for each option of the
//! label. Use it to check a change, and to report a bug by the number of its section, as in "showcase §7".
//!
//! The document is `examples/markdown/showcase.md`. The panel on the left holds the controls:
//!
//! - Layout: the theme, a width limit, the font size, `hug_content`, `overflow_wrap`, the wrap mode and
//!   `max_lines`. A line on each side shows the width limit.
//! - Interaction: `selectable`, `interactable`, the `LinkHandler` of the example (section 21 uses it) and
//!   `url_in_tooltip`.
//! - Code: `scroll_code_blocks`, `shrink_code_blocks`, `code_block_min_width`, the code block buttons, shown
//!   always or on hover, and the syntect theme of the code blocks.
//! - Images, with the `images` feature: what `LinkHandler::load_image` answers for the embedded image and for
//!   the remote ones. Without the feature, each image shows as a link.
//! - Style: the editor of `MarkdownStyle` and of the egui table style.
//! - Streaming: play the document a few characters at a time, step it by a character or a word, or drag the
//!   scrubber to cut it at any character. `heal` closes the open markdown of the prefix, and the fade of the
//!   `streaming` example fades in the newest words. The label keeps one id, so it reuses its caches as in an
//!   app that streams a reply.
//! - Debug: a side pane with the source, which you can edit or replace with your own markdown, the healed
//!   prefix, or the tokens of `egui_markdown::parse`. An outline of the label, and the size that
//!   `calculate_size` measures next to the size that `show` allocates.
//!
//! ```sh
//! cargo run --example showcase
//! cargo run --example showcase --features images
//! ```

use std::borrow::Cow;

use eframe::egui;
use egui::{Stroke, StrokeKind, Vec2};
use egui_markdown::{ImageLoad, LinkHandler, MarkdownLabel};
use fade::fade_in_newest;
use handler::Handler;
use settings::{Settings, WrapMode};
use stream::Stream;

#[path = "../streaming/fade.rs"]
mod fade;
mod handler;
mod settings;
mod stream;

const SHOWCASE: &str = include_str!("../markdown/showcase.md");

fn main() -> eframe::Result {
  env_logger::init(); // Log to stderr (if you run with `RUST_LOG=debug`).

  let options = eframe::NativeOptions {
    viewport: egui::ViewportBuilder::default().with_inner_size([1300.0, 900.0]),
    ..Default::default()
  };

  eframe::run_native(
    "egui_markdown: showcase",
    options,
    Box::new(|cc| {
      // Install the image loaders once, at startup. The embedded image needs no loader for its bytes, but it
      // needs the decoder of the `images` feature.
      #[cfg(feature = "images")]
      egui_extras::install_image_loaders(&cc.egui_ctx);
      handler::include_images(&cc.egui_ctx);
      Ok(Box::new(App::default()))
    }),
  )
}

/// What the side pane shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pane {
  Source,
  Healed,
  Tokens,
}

struct App {
  /// The document. The source pane edits it.
  source: String,
  settings: Settings,
  handler: Handler,
  stream: Stream,
  pane: Option<Pane>,
  outline: bool,
  compare_sizes: bool,
  /// The size from `calculate_size` and the size of the response of `show`, in the last frame.
  sizes: Option<(Vec2, Vec2)>,
  /// The text of the tokens pane, and the text that it is the tokens of.
  tokens: Option<(String, String)>,
}

impl Default for App {
  fn default() -> Self {
    Self {
      source: SHOWCASE.to_owned(),
      settings: Settings::default(),
      handler: Handler::new(ImageLoad::Load, ImageLoad::Load),
      stream: Stream::default(),
      pane: None,
      outline: false,
      compare_sizes: false,
      sizes: None,
      tokens: None,
    }
  }
}

impl eframe::App for App {
  fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
    let dt = ui.input(|i| i.stable_dt);
    self.stream.advance(f64::from(dt), self.source.chars().count());
    if self.stream.playing() {
      ui.request_repaint();
    }

    egui::Panel::left("controls").default_size(330.0).show(ui, |ui| {
      egui::ScrollArea::vertical().show(ui, |ui| self.controls_ui(ui));
    });

    if let Some(pane) = self.pane {
      egui::Panel::right("pane").default_size(420.0).show(ui, |ui| self.pane_ui(ui, pane));
    }

    egui::CentralPanel::default().show(ui, |ui| self.label_ui(ui));
  }
}

impl App {
  fn controls_ui(&mut self, ui: &mut egui::Ui) {
    egui::CollapsingHeader::new("Layout").default_open(true).show(ui, |ui| self.settings.layout_ui(ui));
    egui::CollapsingHeader::new("Interaction").default_open(true).show(ui, |ui| {
      self.settings.interaction_ui(ui);
      ui.label(format!("Last click: {}", self.handler.last_click.borrow()));
    });
    egui::CollapsingHeader::new("Code").default_open(true).show(ui, |ui| self.settings.code_ui(ui));
    egui::CollapsingHeader::new("Images").default_open(true).show(ui, |ui| self.images_ui(ui));
    egui::CollapsingHeader::new("Style").show(ui, |ui| self.settings.style_ui(ui));
    egui::CollapsingHeader::new("Streaming").default_open(true).show(ui, |ui| self.stream.ui(ui, &self.source));
    egui::CollapsingHeader::new("Debug").default_open(true).show(ui, |ui| self.debug_ui(ui));
  }

  #[cfg(feature = "images")]
  fn images_ui(&mut self, ui: &mut egui::Ui) {
    for (name, answer) in [("Embedded:", &mut self.handler.embedded), ("Remote:", &mut self.handler.remote)] {
      ui.horizontal(|ui| {
        ui.label(name);
        ui.radio_value(answer, ImageLoad::Load, "Load");
        ui.radio_value(answer, ImageLoad::Link, "Link");
        ui.radio_value(answer, ImageLoad::Text, "Text");
      });
    }
    if !self.settings.link_handler {
      ui.weak("Without the link handler, the label loads every image.");
    }
  }

  #[cfg(not(feature = "images"))]
  fn images_ui(&mut self, ui: &mut egui::Ui) {
    ui.weak("Without the `images` feature, each image shows as a link. Run with `--features images` to load them.");
  }

  fn debug_ui(&mut self, ui: &mut egui::Ui) {
    ui.horizontal_wrapped(|ui| {
      ui.label("Side pane:");
      ui.radio_value(&mut self.pane, None, "Off");
      ui.radio_value(&mut self.pane, Some(Pane::Source), "Source");
      ui.radio_value(&mut self.pane, Some(Pane::Healed), "Healed");
      ui.radio_value(&mut self.pane, Some(Pane::Tokens), "Tokens");
    });
    ui.checkbox(&mut self.outline, "Outline the response of the label");
    ui.checkbox(&mut self.compare_sizes, "Compare calculate_size with show");
    if let (true, Some((measured, shown))) = (self.compare_sizes, self.sizes) {
      ui.label(format!("calculate_size: {:.1} x {:.1}", measured.x, measured.y));
      ui.label(format!("show: {:.1} x {:.1}", shown.x, shown.y));
      // The measured width is the width of the content, so only the heights must agree.
      if (measured.y - shown.y).abs() > 0.5 {
        ui.colored_label(ui.visuals().error_fg_color, "The heights differ.");
      }
    }
  }

  fn pane_ui(&mut self, ui: &mut egui::Ui, pane: Pane) {
    match pane {
      Pane::Source => self.source_ui(ui),
      Pane::Healed => self.healed_ui(ui),
      Pane::Tokens => self.tokens_ui(ui),
    }
  }

  /// The prefix that shows, and the text that the label parses: the prefix, healed when the label heals it.
  fn prefix(&self) -> (&str, Cow<'_, str>) {
    let end = self.stream.end(&self.source);
    let prefix = &self.source[..end];
    let parsed = if self.stream.heals(&self.source, end) { egui_markdown::heal(prefix) } else { prefix.into() };
    (prefix, parsed)
  }

  fn healed_ui(&mut self, ui: &mut egui::Ui) {
    let (prefix, healed) = self.prefix();
    // What heal removed from the end of the prefix, and what it appended.
    let same = prefix.bytes().zip(healed.bytes()).take_while(|(a, b)| a == b).count();
    let kept = (0..=same).rev().find(|&at| prefix.is_char_boundary(at) && healed.is_char_boundary(at)).unwrap_or(0);
    let label = ui.label(format!("heal removed {:?} and appended {:?}.", &prefix[kept..], &healed[kept..]));
    read_only(ui, &healed, label.id);
  }

  fn tokens_ui(&mut self, ui: &mut egui::Ui) {
    let (_, parsed) = self.prefix();
    // The dump of a long document is slow to build, so the pane builds it again only when the text changes.
    if self.tokens.as_ref().is_none_or(|(text, _)| *text != *parsed) {
      let dump: Vec<String> = egui_markdown::parse(&parsed).tokens.iter().map(|token| format!("{token:?}")).collect();
      let parsed = parsed.into_owned();
      self.tokens = Some((parsed, dump.join("\n")));
    }
    let label = ui.label("The tokens of the text that the label parses, one on each row.");
    read_only(ui, self.tokens.as_ref().map_or("", |(_, dump)| dump), label.id);
  }

  fn source_ui(&mut self, ui: &mut egui::Ui) {
    let old_len = self.source.chars().count();
    let label = ui
      .horizontal(|ui| {
        let label = ui.label("Edit the document, or paste your own markdown.");
        if ui.button("Reset to showcase").clicked() {
          self.source = SHOWCASE.to_owned();
          self.stream.text_changed(old_len, self.source.chars().count());
        }
        label.id
      })
      .inner;
    egui::ScrollArea::vertical().show(ui, |ui| {
      let edit = egui::TextEdit::multiline(&mut self.source).code_editor().desired_width(f32::INFINITY);
      if ui.add(edit).labelled_by(label).changed() {
        self.stream.text_changed(old_len, self.source.chars().count());
      }
    });
  }

  fn label_ui(&mut self, ui: &mut egui::Ui) {
    let end = self.stream.end(&self.source);
    let text = &self.source[..end];
    let heal = self.stream.heals(&self.source, end);
    let fade = self.stream.fade_ahead();
    ui.style_mut().url_in_tooltip = self.settings.url_in_tooltip;
    // A label that does not wrap can be wider than the panel, so it scrolls in both directions.
    let scroll =
      if self.settings.wrap == WrapMode::Extend { egui::ScrollArea::both() } else { egui::ScrollArea::vertical() };
    scroll.auto_shrink(false).stick_to_bottom(self.stream.playing()).show(ui, |ui| {
      if self.settings.limit_width {
        ui.set_max_width(self.settings.width);
        // A line on each side of the width that the label can take.
        let rect = ui.max_rect();
        let stroke = Stroke::new(1.0, ui.visuals().weak_text_color().gamma_multiply(0.5));
        for x in [rect.left(), rect.right()] {
          ui.painter().vline(x, ui.clip_rect().y_range(), stroke);
        }
      }
      // One id for each frame, so the label reuses its caches while the text grows.
      let mut label = MarkdownLabel::new(ui.make_persistent_id("showcase"), text)
        .heal(heal)
        .map_job(fade.map(|ahead| move |_: &egui::Context, job| fade_in_newest(job, ahead)));
      label = self.settings.apply(label);
      if self.settings.link_handler {
        label = label.link_handler(&self.handler as &dyn LinkHandler);
      }
      let measured = self.compare_sizes.then(|| label.calculate_size(ui));
      let output = label.show(ui);
      self.sizes = measured.map(|measured| (measured, output.response.rect.size()));
      if output.response.clicked() && !output.link_clicked {
        *self.handler.last_click.borrow_mut() = "the text".to_owned();
      }
      if self.outline {
        ui.painter().rect_stroke(output.response.rect, 0.0, Stroke::new(1.0, egui::Color32::RED), StrokeKind::Outside);
      }
    });
  }
}

/// Show `text` in a monospace text box that the user can select from but not edit. The widget `label` names it.
fn read_only(ui: &mut egui::Ui, mut text: &str, label: egui::Id) {
  egui::ScrollArea::both().show(ui, |ui| {
    ui.add(egui::TextEdit::multiline(&mut text).code_editor().desired_width(f32::INFINITY)).labelled_by(label);
  });
}

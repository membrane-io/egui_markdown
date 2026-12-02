//! The `LinkHandler` of the showcase, and its embedded image. `tests/showcase.rs` includes this file too.
//!
//! The handler uses the link schemes of the `links` example: `app://` links get a color and a tooltip, a
//! `user://` mention has a custom layout, a `status://` link is a badge inside the text, and a `card://` link is
//! a block widget. It also chooses which images the label loads.

use std::cell::RefCell;

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontId, Response, Ui, Vec2};
use egui_markdown::{ImageLoad, InlineWidgetRow, LinkHandler, LinkStyle};

/// The URI of the image that the showcase embeds, so that it shows without the network.
pub const EMBEDDED_IMAGE_URI: &str = "bytes://showcase.png";

/// Make the embedded image available to the image loaders of `ctx`. Call it once, at startup.
pub fn include_images(ctx: &egui::Context) {
  ctx.include_bytes(EMBEDDED_IMAGE_URI, include_bytes!("showcase.png"));
}

/// Styles the links of the app schemes, and answers `load_image` for the embedded and the remote images.
pub struct Handler {
  /// What the label does with a `bytes://` image, which the app embeds.
  pub embedded: ImageLoad,
  /// What the label does with every other image, which can come from the network.
  pub remote: ImageLoad,
  /// The href of the last link that the handler saw a click on.
  pub last_click: RefCell<String>,
}

impl Handler {
  /// A handler with the answers `embedded` and `remote` for `load_image`.
  pub fn new(embedded: ImageLoad, remote: ImageLoad) -> Self {
    Self { embedded, remote, last_click: RefCell::new("nothing yet".to_owned()) }
  }
}

impl LinkHandler for Handler {
  fn link_style(&self, href: &str) -> Option<LinkStyle> {
    href.starts_with("app://").then_some(LinkStyle { color: Some(Color32::from_rgb(230, 120, 40)), underline: true })
  }

  fn hover_text(&self, href: &str) -> Option<String> {
    href.strip_prefix("app://").map(|page| format!("Opens the {page} page of the app"))
  }

  fn click(&self, _text: &str, href: &str, _ui: &mut Ui) -> bool {
    *self.last_click.borrow_mut() = href.to_owned();
    // Return `true` for the links that the app handles. The label opens the other links in the browser.
    !href.starts_with("https://")
  }

  fn layout_link(&self, _ui: &Ui, text: &str, href: &str, job: &mut LayoutJob, font: &FontId, color: Color32) -> bool {
    if href.starts_with("user://") {
      let color = Color32::from_rgb(70, 130, 230);
      job.append(&format!("@{text}"), 0.0, TextFormat { font_id: font.clone(), color, ..Default::default() });
      true
    } else if href.starts_with("status://") {
      // This text sets the width of the badge. `color` is transparent, so the text does not show.
      job.append(&badge_text(text), 0.0, TextFormat { font_id: font.clone(), color, ..Default::default() });
      true
    } else {
      false
    }
  }

  fn inline_widget_size(&self, href: &str, font: &FontId) -> Option<Vec2> {
    href.starts_with("status://").then(|| Vec2::new(0.0, font.size + 4.0))
  }

  fn paint_inline_widget(&self, ui: &mut Ui, text: &str, href: &str, font: &FontId, rows: &[InlineWidgetRow]) {
    let fill = if href == "status://passing" { Color32::from_rgb(40, 150, 70) } else { Color32::from_rgb(200, 60, 60) };
    let badge_text: Vec<char> = badge_text(text).chars().collect();
    // A badge that wraps covers more than one row. Paint the part of the text that each row holds.
    for row in rows {
      let row_text: String = badge_text[row.chars.clone()].iter().collect();
      ui.painter().rect_filled(row.rect, row.rect.height() / 2.0, fill);
      ui.painter().text(row.rect.center(), egui::Align2::CENTER_CENTER, row_text, font.clone(), Color32::WHITE);
    }
  }

  fn is_block_widget(&self, href: &str) -> bool {
    href.starts_with("card://")
  }

  fn block_widget(&self, ui: &mut Ui, text: &str, href: &str) -> Option<Response> {
    let frame = egui::Frame::group(ui.style()).show(ui, |ui| {
      ui.horizontal(|ui| {
        ui.strong(text);
        if ui.button("Open").clicked() {
          *self.last_click.borrow_mut() = href.to_owned();
        }
      });
    });
    Some(frame.response)
  }

  fn load_image(&self, url: &str) -> ImageLoad {
    if url.starts_with("bytes://") {
      self.embedded
    } else {
      self.remote
    }
  }

  // The label caches its layout with the answers of `load_image`, so each pair of answers has its own id. The
  // handler also lays out links in its own way, so no id is 0, the id of a label without a handler.
  fn id(&self) -> u64 {
    1 + 3 * answer_index(self.embedded) + answer_index(self.remote)
  }
}

/// A number for each answer of `load_image`.
fn answer_index(answer: ImageLoad) -> u64 {
  match answer {
    ImageLoad::Load => 0,
    ImageLoad::Link => 1,
    _ => 2,
  }
}

/// The text of a status badge. No-break spaces pad it, so that a row does not end with the space at the start of
/// the badge, and the badge moves to the next row as a whole while it fits.
fn badge_text(text: &str) -> String {
  format!("\u{a0}{text}\u{a0}")
}

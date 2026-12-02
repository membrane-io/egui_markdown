//! A link that [`LinkHandler::layout_link`] lays out has the row height of the text around it.

use egui::text::LayoutJob;
use egui::{pos2, vec2, Color32, Context, FontId, Id, RawInput, Rect, TextFormat, Ui, UiBuilder, Vec2};
use egui_markdown::{LinkHandler, MarkdownLabel};

/// A handler that shows a `user://` link as a mention, `@` and the link text, in one section with the given
/// `line_height` and the font size times `scale`.
struct Mention {
  line_height: Option<f32>,
  scale: f32,
}

impl Mention {
  /// A mention in the font of the text around it, with no line height, as most handlers write it.
  const PLAIN: Self = Self { line_height: None, scale: 1.0 };
}

impl LinkHandler for Mention {
  fn layout_link(&self, _ui: &Ui, text: &str, href: &str, job: &mut LayoutJob, font: &FontId, color: Color32) -> bool {
    if !href.starts_with("user://") {
      return false;
    }
    let font_id = FontId::new(font.size * self.scale, font.family.clone());
    job.append(
      &format!("@{text}"),
      0.0,
      TextFormat { font_id, color, line_height: self.line_height, ..Default::default() },
    );
    true
  }
}

/// The size that `calculate_size` measures and the size that `show` allocates for `text`, after two frames.
fn measure_and_show(text: &str, handler: &Mention) -> (Vec2, Vec2) {
  let ctx = Context::default();
  let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(500.0, 800.0));
  let label = || MarkdownLabel::new(Id::NULL.with(text), text).link_handler(handler);
  let mut measured = Vec2::ZERO;
  let mut shown = Vec2::ZERO;
  for _ in 0..2 {
    let mut output = ctx.run_ui(RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
      let mut child = ui.new_child(UiBuilder::new().max_rect(screen));
      measured = label().calculate_size(&mut child);
      shown = label().show(&mut child).response.rect.size();
    });
    output.textures_delta.clear();
  }
  (measured, shown)
}

/// The height of `text` with the link `link` and with its place taken by the plain text `plain`. Each label
/// also measures what it shows.
fn heights(link: &str, plain: &str, handler: &Mention) -> (f32, f32) {
  let (link_measured, link_shown) = measure_and_show(link, handler);
  let (plain_measured, plain_shown) = measure_and_show(plain, handler);
  assert!((link_measured.y - link_shown.y).abs() < 0.5, "{link:?} measured {link_measured:?}, shown {link_shown:?}");
  assert!(
    (plain_measured.y - plain_shown.y).abs() < 0.5,
    "{plain:?} measured {plain_measured:?}, shown {plain_shown:?}"
  );
  (link_shown.y, plain_shown.y)
}

/// A row that holds only a link from `layout_link`, with no line height, is as tall as a row of body text.
#[test]
fn a_row_with_only_a_laid_out_link_has_the_body_row_height() {
  let (link, plain) = heights("[Ada](user://ada)", "@Ada", &Mention::PLAIN);
  assert_eq!(link, plain);
  let (link, plain) = heights("Above\n\n[Ada](user://ada)\n\nBelow", "Above\n\n@Ada\n\nBelow", &Mention::PLAIN);
  assert_eq!(link, plain);
}

/// A link from `layout_link` in a heading has the row height of the heading.
#[test]
fn a_laid_out_link_in_a_heading_has_the_heading_row_height() {
  for prefix in ["# ", "### ", "###### "] {
    let (link, plain) = heights(&format!("{prefix}[Ada](user://ada)"), &format!("{prefix}@Ada"), &Mention::PLAIN);
    assert_eq!(link, plain, "{prefix:?}");
  }
}

/// A link from `layout_link` in a table cell has the row height of the text of a cell.
#[test]
fn a_laid_out_link_in_a_table_cell_has_the_cell_row_height() {
  let (link, plain) = heights("| who |\n|---|\n| [Ada](user://ada) |", "| who |\n|---|\n| @Ada |", &Mention::PLAIN);
  assert_eq!(link, plain);
}

/// A line height that the handler sets stays, also when it is shorter than the body row. A section with no line
/// height in a font taller than the body row gets the row height of its font.
#[test]
fn a_laid_out_link_keeps_the_row_height_that_the_handler_sets() {
  let (body, _) = heights("[Ada](user://ada)", "@Ada", &Mention::PLAIN);

  let tall = Mention { line_height: Some(body + 13.0), ..Mention::PLAIN };
  let (link, _) = heights("[Ada](user://ada)", "@Ada", &tall);
  assert_eq!(link, body + 13.0);

  let short = Mention { line_height: Some(body - 5.0), ..Mention::PLAIN };
  let (link, _) = heights("[Ada](user://ada)", "@Ada", &short);
  assert_eq!(link, body - 5.0);

  let large = Mention { scale: 2.0, ..Mention::PLAIN };
  let (link, _) = heights("[Ada](user://ada)", "@Ada", &large);
  let ctx = Context::default();
  let mut output = ctx.run_ui(RawInput::default(), |ui| {
    let font = FontId::proportional(egui::TextStyle::Body.resolve(ui.style()).size * 2.0);
    let font_row = ui.fonts_mut(|f| f.row_height(&font));
    assert!(font_row > body, "the large font has a row of {font_row}, taller than {body}");
    assert!((link - font_row).abs() < 0.5, "the large mention is {link} tall, its font row {font_row}");
  });
  output.textures_delta.clear();
}

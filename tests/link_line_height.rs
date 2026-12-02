//! A link that [`LinkHandler::layout_link`] lays out has the row height of the text around it.

use egui::text::LayoutJob;
use egui::{pos2, vec2, Align, Color32, Context, FontId, Id, RawInput, Rect, TextFormat, Ui, UiBuilder, Vec2};
use egui_markdown::{LinkHandler, MarkdownLabel};

/// A handler that shows a `user://` link as a mention, `@` and the link text, in one section with the given
/// `line_height`, the font size times `scale`, and the given `valign`.
struct Mention {
  line_height: Option<f32>,
  scale: f32,
  valign: Align,
}

impl Mention {
  /// A mention in the font of the text around it, with no line height and the default `valign`, as most
  /// handlers write it.
  const PLAIN: Self = Self { line_height: None, scale: 1.0, valign: Align::BOTTOM };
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
      TextFormat { font_id, color, line_height: self.line_height, valign: self.valign, ..Default::default() },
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

/// The baseline of the `@` of the mention in `text`, and the baseline of each other glyph in its row, after two
/// frames. A baseline is the y of the glyph in its row.
fn baselines(text: &str, handler: &Mention) -> (f32, Vec<(char, f32)>) {
  let ctx = Context::default();
  let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(500.0, 800.0));
  let mut output = ctx.run_ui(RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
    MarkdownLabel::new(Id::NULL.with(text), text).link_handler(handler).show(ui);
  });
  output.textures_delta.clear();
  let output = ctx.run_ui(RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
    MarkdownLabel::new(Id::NULL.with(text), text).link_handler(handler).show(ui);
  });
  for clipped in &output.shapes {
    let egui::Shape::Text(shape) = &clipped.shape else { continue };
    for row in &shape.galley.rows {
      let Some(at) = row.glyphs.iter().find(|glyph| glyph.chr == '@') else { continue };
      let others = row.glyphs.iter().filter(|glyph| glyph.chr != '@' && !glyph.chr.is_whitespace());
      return (at.pos.y, others.map(|glyph| (glyph.chr, glyph.pos.y)).collect());
    }
  }
  panic!("{text:?} paints no `@`");
}

/// A link from `layout_link` with no line height sits on the baseline of the text around it, in a paragraph and
/// in a heading.
#[test]
fn a_laid_out_link_sits_on_the_baseline_of_the_text_around_it() {
  for text in [
    "Hello [Ada](user://plain) world",
    "Above\n\nHello [Ada](user://plain) world\n\nBelow",
    "# Hello [Ada](user://plain) world",
    "### Hello [Ada](user://plain) world",
  ] {
    let (link, row) = baselines(text, &Mention::PLAIN);
    for (chr, baseline) in row {
      assert_eq!(link, baseline, "{text:?}: the link has its baseline at {link}, {chr:?} at {baseline}");
    }
  }
}

/// A link from `layout_link` with no line height is centered in the row height that the label gives it, so its
/// `valign` has no effect. A handler that sets the line height of its section places it with `valign`, as a
/// superscript does.
#[test]
fn a_laid_out_link_with_no_line_height_ignores_valign() {
  let text = "Hello [Ada](user://plain) world";
  let small = Mention { scale: 0.6, ..Mention::PLAIN };
  let (bottom, _) = baselines(text, &small);
  let (top, _) = baselines(text, &Mention { valign: Align::TOP, ..small });
  assert_eq!(top, bottom);

  let ctx = Context::default();
  let mut font_row = 0.0;
  let mut output = ctx.run_ui(RawInput::default(), |ui| {
    let font = FontId::proportional(egui::TextStyle::Body.resolve(ui.style()).size * 0.6);
    font_row = ui.fonts_mut(|f| f.row_height(&font));
  });
  output.textures_delta.clear();
  let superscript = Mention { line_height: Some(font_row), valign: Align::TOP, ..small };
  let (link, row) = baselines(text, &superscript);
  let (_, body) = row[0];
  assert!(link < top, "the superscript has its baseline at {link}, above the centered link at {top}");
  assert!(link < body, "the superscript has its baseline at {link}, above the text at {body}");
}

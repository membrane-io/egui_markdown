//! A link with formatted text, such as `[**bold** plain](url)`, gives a token for each styled run. A link that the
//! `LinkHandler` takes over, as a block widget, an inline widget or with `layout_link`, still reaches the handler
//! once, with the text of the whole link.

use std::cell::RefCell;

use egui::text::LayoutJob;
use egui::{
  pos2, vec2, Color32, Context, FontFamily, FontId, Id, RawInput, Rect, Response, Stroke, TextFormat, Ui, Vec2,
};
use egui_markdown::{InlineWidgetRow, LinkHandler, MarkdownLabel};

/// A handler that records each call that shows a link, with its text. A `block:` link is a block widget, an
/// `inline:` link an inline widget, a `slot:` link an inline widget with the placeholder of the label, and a
/// `custom:` link has the sections of `layout_link`. A `fontdep:` link has the sections of `layout_link` only in a
/// proportional font, and the handler records the fonts that it gets.
#[derive(Default)]
struct Recorder {
  calls: RefCell<Vec<(&'static str, String)>>,
  fonts: RefCell<Vec<FontId>>,
  /// The calls of `is_block_widget` and `link_style`, which ask about a link.
  queries: RefCell<Vec<&'static str>>,
}

impl Recorder {
  fn record(&self, method: &'static str, text: &str) {
    self.calls.borrow_mut().push((method, text.to_owned()));
  }
}

impl LinkHandler for Recorder {
  fn layout_link(&self, _ui: &Ui, text: &str, href: &str, job: &mut LayoutJob, font: &FontId, color: Color32) -> bool {
    self.record("layout_link", text);
    if href.starts_with("fontdep:") {
      self.fonts.borrow_mut().push(font.clone());
      if font.family == FontFamily::Proportional {
        job.append(text, 0.0, TextFormat::simple(font.clone(), color));
        return true;
      }
      return false;
    }
    if href.starts_with("custom:") || href.starts_with("inline:") {
      job.append(text, 0.0, TextFormat::simple(font.clone(), color));
      return true;
    }
    false
  }

  fn inline_widget_size(&self, href: &str, font: &FontId) -> Option<Vec2> {
    (href.starts_with("inline:") || href.starts_with("slot:")).then(|| vec2(10.0, font.size))
  }

  fn paint_inline_widget(&self, _ui: &mut Ui, text: &str, _href: &str, _font: &FontId, _rows: &[InlineWidgetRow]) {
    self.record("paint_inline_widget", text);
  }

  fn is_block_widget(&self, href: &str) -> bool {
    self.queries.borrow_mut().push("is_block_widget");
    href.starts_with("block:")
  }

  fn link_style(&self, _href: &str) -> Option<egui_markdown::LinkStyle> {
    self.queries.borrow_mut().push("link_style");
    None
  }

  fn block_widget(&self, ui: &mut Ui, text: &str, _href: &str) -> Option<Response> {
    self.record("block_widget", text);
    Some(ui.label(text))
  }
}

/// The calls of the handler in the first frame of a label of `md`, and the text that the label painted.
fn calls(md: &str) -> (Vec<(&'static str, String)>, String) {
  let ctx = Context::default();
  let recorder = Recorder::default();
  let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 400.0));
  let mut output = ctx.run_ui(RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
    MarkdownLabel::new(Id::NULL.with("link_runs"), md).link_handler(&recorder).show(ui);
  });
  output.textures_delta.clear();
  let mut painted = String::new();
  let mut stack: Vec<egui::Shape> = output.shapes.into_iter().map(|s| s.shape).collect();
  while let Some(shape) = stack.pop() {
    match shape {
      egui::Shape::Vec(inner) => stack.extend(inner),
      egui::Shape::Text(text) => painted.push_str(text.galley.text()),
      _ => {}
    }
  }
  (recorder.calls.into_inner(), painted)
}

#[track_caller]
fn assert_calls(md: &str, expected: &[(&'static str, &str)]) {
  let (calls, _) = calls(md);
  let expected: Vec<(&'static str, String)> = expected.iter().map(|(m, t)| (*m, (*t).to_owned())).collect();
  assert_eq!(calls, expected, "the calls of the handler for {md:?}");
}

#[test]
fn a_formatted_block_widget_link_is_one_block_widget() {
  assert_calls("[**Bold** plain](block:x)", &[("block_widget", "Bold plain")]);
}

#[test]
fn a_formatted_inline_widget_link_is_one_inline_widget() {
  assert_calls(
    "Before [**Bold** plain `code`](inline:x) after.",
    &[("layout_link", "Bold plain code"), ("paint_inline_widget", "Bold plain code")],
  );
}

#[test]
fn a_formatted_link_with_the_sections_of_layout_link_is_laid_out_once() {
  assert_calls("Before [**Bold** plain](custom:x) after.", &[("layout_link", "Bold plain")]);
  let (_, painted) = calls("Before [**Bold** plain](custom:x) after.");
  assert_eq!(painted.matches("Bold plain").count(), 1, "the link shows once: {painted:?}");
}

/// A plain link asks `layout_link` once, and then shows each run in its own style.
#[test]
fn a_formatted_plain_link_asks_layout_link_once() {
  assert_calls("Before [**Bold** plain](https://example.com) after.", &[("layout_link", "Bold plain")]);
}

/// The fonts that the handler got for the link of `md`.
fn fonts(md: &str) -> Vec<FontId> {
  let ctx = Context::default();
  let recorder = Recorder::default();
  let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 400.0));
  let mut output = ctx.run_ui(RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
    MarkdownLabel::new(Id::NULL.with("link_runs"), md).link_handler(&recorder).show(ui);
  });
  output.textures_delta.clear();
  recorder.fonts.into_inner()
}

/// The handler gets the font of the text around the link, also when all the text of the link is inline code, as
/// in `` [`code`](url) ``. A code span cannot hold a link, so code in a link is never the style around it.
#[test]
fn a_link_of_inline_code_reaches_the_handler_in_the_font_around_it() {
  let body = FontId::proportional(egui::Style::default().text_styles[&egui::TextStyle::Body].size);
  for md in ["Before [`code`](fontdep:x) after.", "Before [**`x`**](fontdep:x) after."] {
    assert_eq!(fonts(md), std::slice::from_ref(&body), "{md:?}");
  }
  let heading = fonts("# Heading [`code`](fontdep:x)");
  assert!(heading.len() == 1 && heading[0].family == FontFamily::Proportional, "a link in a heading: {heading:?}");
  assert!(heading[0].size > body.size, "a link in a heading has the size of the heading: {heading:?}");
}

/// The transparent placeholder of an inline widget has no strikethrough, italics or background from the runs of
/// the link, which would show around the widget.
#[test]
fn the_placeholder_of_an_inline_widget_has_no_decoration_from_the_link() {
  for md in ["A [~~gone~~](slot:x) b", "A [*slant*](slot:x) b", "A [`code`](slot:x) b", "A [**`x`** ~~y~~](slot:x) b"] {
    let ctx = Context::default();
    let recorder = Recorder::default();
    let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 400.0));
    let mut sections = Vec::new();
    let mut output = ctx.run_ui(RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
      let (_, galley, _) = MarkdownLabel::new(Id::NULL.with("slot"), md).link_handler(&recorder).layout_in_ui(ui);
      sections = galley.job.sections.clone();
    });
    output.textures_delta.clear();
    let placeholders: Vec<_> = sections.iter().filter(|s| s.format.color == Color32::TRANSPARENT).collect();
    assert_eq!(placeholders.len(), 1, "{md:?}: one placeholder");
    let format = &placeholders[0].format;
    assert_eq!(format.strikethrough, Stroke::NONE, "{md:?}: the strikethrough of the placeholder");
    assert_eq!(format.underline, Stroke::NONE, "{md:?}: the underline of the placeholder");
    assert!(!format.italics, "{md:?}: the placeholder is not italic");
    assert_eq!(format.background, Color32::TRANSPARENT, "{md:?}: the background of the placeholder");
  }
}

/// The height of a label of `md` with the recorder.
fn height(md: &str) -> f32 {
  let ctx = Context::default();
  let recorder = Recorder::default();
  let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 800.0));
  let mut height = 0.0;
  let mut output = ctx.run_ui(RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
    let top = ui.min_rect().top();
    MarkdownLabel::new(Id::NULL.with("height"), md).link_handler(&recorder).show(ui);
    height = ui.min_rect().bottom() - top;
  });
  output.textures_delta.clear();
  height
}

/// Two block widgets next to each other have the space between two blocks, and not more: the empty text that keeps
/// the two links apart is not content.
#[test]
fn two_block_widgets_next_to_each_other_have_the_space_between_blocks() {
  for (touching, apart) in [
    ("[a](block:x)[b](block:x)", "[a](block:x)\n\n[b](block:x)"),
    ("[**a**](block:x)[*b*](block:x)", "[**a**](block:x)\n\n[*b*](block:x)"),
    ("text [**a** b](block:x)[c](block:x) end", "text [**a** b](block:x)\n\n[c](block:x) end"),
  ] {
    let (touching_height, apart_height) = (height(touching), height(apart));
    assert!(
      (touching_height - apart_height).abs() < 0.5,
      "{touching:?} is {touching_height} high, and {apart:?} {apart_height}"
    );
  }
}

/// The calls of `is_block_widget` and `link_style` in two frames of a label of `md`.
fn queries(md: &str) -> Vec<&'static str> {
  let ctx = Context::default();
  let recorder = Recorder::default();
  let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 400.0));
  for _ in 0..2 {
    let mut output = ctx.run_ui(RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
      MarkdownLabel::new(Id::NULL.with("queries"), md).link_handler(&recorder).show(ui);
    });
    output.textures_delta.clear();
  }
  recorder.queries.into_inner()
}

/// The label asks the handler about a link with formatted text as often as about a link of plain text, on the
/// whole-document path and on the segmented path, where a quote is.
#[test]
fn the_label_asks_about_a_formatted_link_as_often_as_about_a_plain_link() {
  for before in ["", "> A quote.\n\n"] {
    let plain = queries(&format!("{before}Before [bold plain code](https://example.com) after."));
    let formatted = queries(&format!("{before}Before [**bold** plain `code`](https://example.com) after."));
    assert_eq!(formatted, plain, "{before:?}");
  }
}

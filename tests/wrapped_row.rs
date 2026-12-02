//! egui keeps the x where a row starts in the position of the row, and the x of each glyph from the start of its
//! row. A row that a list item wraps onto starts at the wrap indent of the item, so the hover underline, the
//! hover and click area of a link, inline widgets and task boxes add the x of the row to the x of a glyph.

use std::cell::RefCell;
use std::ops::Range;

use egui::epaint::{ClippedShape, Shape, TextShape};
use egui::{
  pos2, vec2, Color32, Context, CursorIcon, Event, FontId, Id, Modifiers, Order, OutputCommand, PointerButton, Pos2,
  Rangef, RawInput, Rect, Ui, UiBuilder, Vec2,
};
use egui_markdown::{InlineWidgetRow, LinkHandler, MarkdownLabel};

/// The width of the label.
const WIDTH: f32 = 480.0;

const LINK_TEXT: &str = "this link text is long enough to wrap onto the next row of the label";

/// A link that wraps in a list item, in a quote, in a list in a quote, in a nested list, and in an ordered list
/// with a wide marker. Plain text follows each link on its last row. Each text comes with whether the rows it
/// wraps onto start past the left edge of the galley, as in a list item.
fn wrapped_links() -> Vec<(String, bool)> {
  let link = format!("A link that wraps: [{LINK_TEXT}](https://example.com) and then plain text.");
  vec![
    (format!("- {link}"), true),
    (format!("> {link}"), false),
    (format!("> - {link}"), true),
    (format!("- outer\n  - {link}"), true),
    (format!("10. {link}"), true),
  ]
}

/// What one frame of the label gives.
struct Frame {
  shapes: Vec<ClippedShape>,
  cursor: CursorIcon,
  link_clicked: bool,
  urls: Vec<String>,
  copied: Option<String>,
}

/// A label of `text`, `width` wide, in its own context. The tooltip shows with no delay, and shows the URL.
struct Fixture<'a> {
  ctx: Context,
  text: &'a str,
  handler: Option<&'a dyn LinkHandler>,
  selectable: bool,
  width: f32,
}

impl<'a> Fixture<'a> {
  fn new(text: &'a str) -> Self {
    let ctx = Context::default();
    ctx.global_style_mut(|style| {
      style.url_in_tooltip = true;
      style.interaction.tooltip_delay = 0.0;
      style.interaction.show_tooltips_only_when_still = false;
    });
    Self { ctx, text, handler: None, selectable: false, width: WIDTH }
  }

  fn frame(&self, events: Vec<Event>) -> Frame {
    let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 600.0));
    let mut result = None;
    let mut output = self.ctx.run_ui(RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
      let max_rect = Rect::from_min_size(pos2(8.0, 8.0), vec2(self.width, 584.0));
      let mut child = ui.new_child(UiBuilder::new().max_rect(max_rect));
      let mut label = MarkdownLabel::new(Id::NULL.with("wrapped_row"), self.text).selectable(self.selectable);
      if let Some(handler) = self.handler {
        label = label.link_handler(handler);
      }
      let out = label.show(&mut child);
      result = Some(out.link_clicked);
    });
    output.textures_delta.clear();
    let mut urls = Vec::new();
    let mut copied = None;
    for command in output.platform_output.commands {
      match command {
        OutputCommand::OpenUrl(open) => urls.push(open.url),
        OutputCommand::CopyText(text) => copied = Some(text),
        _ => {}
      }
    }
    let link_clicked = result.unwrap();
    Frame { shapes: output.shapes, cursor: output.platform_output.cursor_icon, link_clicked, urls, copied }
  }

  fn tooltip(&self) -> bool {
    self.ctx.memory(|mem| mem.areas().visible_layer_ids().iter().any(|layer| layer.order == Order::Tooltip))
  }
}

/// The glyphs of a run of characters on one row, on the screen.
#[derive(Debug)]
struct GlyphRow {
  /// The x of the row in its galley.
  row_x: f32,
  /// The left edge of the first glyph, whitespace or not.
  left: f32,
  /// From the left edge of the first glyph that is not whitespace to the right edge of the last one.
  x: Rangef,
  baseline: f32,
  ascent: f32,
  descent: f32,
  /// The text of the glyphs.
  text: String,
}

impl GlyphRow {
  fn center(&self) -> Pos2 {
    pos2(self.x.center(), self.baseline - self.ascent / 2.0)
  }
}

/// The text shapes in `shapes`.
fn text_shapes(shapes: &[ClippedShape]) -> Vec<&TextShape> {
  fn collect<'s>(shape: &'s Shape, out: &mut Vec<&'s TextShape>) {
    match shape {
      Shape::Text(text) => out.push(text),
      Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, out)),
      _ => {}
    }
  }
  let mut out = Vec::new();
  shapes.iter().for_each(|clipped| collect(&clipped.shape, &mut out));
  out
}

/// The rows of the glyphs of the first `needle` in the galley that holds it. The x of a glyph on the screen is
/// the position of the galley, plus the x of its row, plus its own x.
fn glyph_rows(shapes: &[ClippedShape], needle: &str) -> Vec<GlyphRow> {
  let texts = text_shapes(shapes);
  let shape = texts.iter().find(|t| t.galley.text().contains(needle)).unwrap_or_else(|| panic!("no {needle:?}"));
  let galley = &shape.galley;
  let byte = galley.text().find(needle).unwrap();
  let start = galley.text()[..byte].chars().count();
  let chars: Range<usize> = start..start + needle.chars().count();
  let mut rows = Vec::new();
  let mut row_start = 0;
  for row in &galley.rows {
    let mut out: Option<GlyphRow> = None;
    for (i, glyph) in row.glyphs.iter().enumerate() {
      if !chars.contains(&(row_start + i)) {
        continue;
      }
      let x = shape.pos.x + row.pos.x + glyph.pos.x;
      let out = out.get_or_insert_with(|| GlyphRow {
        row_x: row.pos.x,
        left: x,
        x: Rangef::NOTHING,
        baseline: shape.pos.y + row.pos.y + glyph.pos.y,
        ascent: glyph.font_ascent,
        descent: glyph.font_height - glyph.font_ascent,
        text: String::new(),
      });
      out.text.push(glyph.chr);
      if !glyph.chr.is_whitespace() {
        out.x = out.x.union(Rangef::new(x, x + glyph.advance_width));
      }
    }
    rows.extend(out);
    row_start += row.char_count_including_newline().0;
  }
  rows
}

/// The horizontal line segments of `color` in `shapes`, sorted by y.
fn underlines(shapes: &[ClippedShape], color: Color32) -> Vec<[Pos2; 2]> {
  fn collect(shape: &Shape, color: Color32, out: &mut Vec<[Pos2; 2]>) {
    match shape {
      Shape::LineSegment { points, stroke } if stroke.color == color && points[0].y == points[1].y => {
        out.push(*points);
      }
      Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, color, out)),
      _ => {}
    }
  }
  let mut out = Vec::new();
  shapes.iter().for_each(|clipped| collect(&clipped.shape, color, &mut out));
  out.sort_by(|a, b| a[0].y.total_cmp(&b[0].y));
  out
}

/// What a hover on `pos` and then a click there give.
struct Interaction {
  cursor: CursorIcon,
  tooltip: bool,
  underlines: Vec<[Pos2; 2]>,
  link_clicked: bool,
  urls: Vec<String>,
}

/// Hover `pos` in a new label of `text`, and click there.
fn hover_and_click(text: &str, pos: Pos2) -> Interaction {
  let fixture = Fixture::new(text);
  fixture.frame(Vec::new());
  // A new tooltip area is invisible in its first frame, so the pointer stays on the link for a few frames.
  let cursor = fixture.frame(vec![Event::PointerMoved(pos)]).cursor;
  fixture.frame(Vec::new());
  let hovered = fixture.frame(Vec::new());
  let tooltip = fixture.tooltip();
  let link_color = fixture.ctx.global_style().visuals.hyperlink_color;
  let underlines = underlines(&hovered.shapes, link_color);
  let button =
    |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
  fixture.frame(vec![button(true)]);
  let clicked = fixture.frame(vec![button(false)]);
  Interaction { cursor, tooltip, underlines, link_clicked: clicked.link_clicked, urls: clicked.urls }
}

/// The rows of the link in a label of `text`. The link wraps, and the rows it wraps onto start past the left
/// edge of the galley when `indented`.
fn link_rows(text: &str, indented: bool) -> Vec<GlyphRow> {
  let rows = glyph_rows(&Fixture::new(text).frame(Vec::new()).shapes, LINK_TEXT);
  assert!(rows.len() >= 2, "the link wraps in {text:?}: {rows:?}");
  assert!(rows[1..].iter().all(|row| (row.row_x > 0.0) == indented), "the wrapped rows in {text:?}: {rows:?}");
  rows
}

/// On each row of the link, the hover underline spans the glyphs of the link, and sits just below their
/// baseline.
#[test]
fn the_hover_underline_of_a_wrapped_link_is_under_its_glyphs() {
  for (text, indented) in wrapped_links() {
    let rows = link_rows(&text, indented);
    let hover = hover_and_click(&text, rows[0].center());
    assert_eq!(hover.underlines.len(), rows.len(), "one underline for each row in {text:?}: {:?}", hover.underlines);
    for (row, [a, b]) in rows.iter().zip(&hover.underlines) {
      let what = format!("the underline {a:?}..{b:?} of {:?} in {text:?}", row.text);
      assert!((a.x - row.x.min).abs() < 0.01 && (b.x - row.x.max).abs() < 0.01, "{what}: glyphs at {:?}", row.x);
      assert!(row.baseline < a.y && a.y <= row.baseline + row.descent + 0.5, "{what}: baseline {}", row.baseline);
    }
  }
}

/// A hover on each row of a wrapped link, at its centre and near each end, gives the pointing hand and the
/// tooltip, and a click there opens the link.
#[test]
fn a_hover_and_a_click_on_each_row_of_a_wrapped_link_reach_the_link() {
  for (text, indented) in wrapped_links() {
    for row in link_rows(&text, indented) {
      let y = row.center().y;
      for x in [row.x.min + 2.0, row.x.center(), row.x.max - 2.0] {
        let what = format!("at x {x} on {:?} at {:?} in {text:?}", row.text, row.x);
        let result = hover_and_click(&text, pos2(x, y));
        assert_eq!(result.cursor, CursorIcon::PointingHand, "the cursor {what}");
        assert!(result.tooltip, "the tooltip {what}");
        assert!(result.link_clicked, "the click {what}");
        assert_eq!(result.urls, ["https://example.com"], "{what}");
      }
    }
  }
}

/// A link with formatted runs, bold text and inline code, is one link: a hover on any run underlines the link with
/// one line on each of its rows, from its first glyph to its last on the row, and a click on any run opens the link.
#[test]
fn a_hover_and_a_click_on_each_run_of_a_formatted_link_reach_the_whole_link() {
  let text = "A link that wraps: [this **link text** is long enough to wrap onto the next `row` of the \
              label](https://example.com) and then plain text.";
  let rows = glyph_rows(&Fixture::new(text).frame(Vec::new()).shapes, LINK_TEXT);
  assert!(rows.len() >= 2, "the link wraps: {rows:?}");
  for run in ["this", "link text", "row"] {
    let center = glyph_rows(&Fixture::new(text).frame(Vec::new()).shapes, run)[0].center();
    let result = hover_and_click(text, center);
    assert!(result.link_clicked, "a click on {run:?} opens the link");
    assert_eq!(result.urls, ["https://example.com"], "a click on {run:?}");
    for row in &rows {
      let on_row: Vec<_> = result
        .underlines
        .iter()
        .filter(|[a, _]| row.baseline - 1.0 < a.y && a.y <= row.baseline + row.descent + 2.0)
        .collect();
      assert_eq!(on_row.len(), 1, "a hover on {run:?} draws one underline on the row {:?}: {on_row:?}", row.text);
      let left = on_row.iter().map(|[a, _]| a.x).fold(f32::INFINITY, f32::min);
      let right = on_row.iter().map(|[_, b]| b.x).fold(f32::NEG_INFINITY, f32::max);
      assert!(
        (left - row.x.min).abs() < 0.5 && (right - row.x.max).abs() < 0.5,
        "a hover on {run:?} underlines {left}..{right} of the row {:?} at {:?}",
        row.text,
        row.x
      );
    }
  }
}

/// A handler that records the text of each click and lets the label open the link.
#[derive(Default)]
struct ClickRecorder(RefCell<Vec<String>>);

impl LinkHandler for ClickRecorder {
  fn click(&self, text: &str, _href: &str, _ui: &mut Ui) -> bool {
    self.0.borrow_mut().push(text.to_owned());
    false
  }
}

/// Two links next to each other with the same href are two links: a hover on one underlines only that one, and a
/// click on it gives its own text.
#[test]
fn two_links_next_to_each_other_with_the_same_href_stay_apart() {
  let text = "Two links: [first](https://example.com)[second](https://example.com) and text.";
  let first = glyph_rows(&Fixture::new(text).frame(Vec::new()).shapes, "first")[0].x;
  let hover = hover_and_click(
    text,
    pos2(first.center(), glyph_rows(&Fixture::new(text).frame(Vec::new()).shapes, "first")[0].center().y),
  );
  let [[a, b]] = hover.underlines[..] else { panic!("one underline, got {:?}", hover.underlines) };
  assert!(
    (a.x - first.min).abs() < 0.5 && (b.x - first.max).abs() < 0.5,
    "the underline {a:?}..{b:?}, the link at {first:?}"
  );

  let recorder = ClickRecorder::default();
  let mut fixture = Fixture::new(text);
  fixture.handler = Some(&recorder);
  let pos = glyph_rows(&fixture.frame(Vec::new()).shapes, "second")[0].center();
  fixture.frame(vec![Event::PointerMoved(pos)]);
  let button =
    |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
  fixture.frame(vec![button(true)]);
  fixture.frame(vec![button(false)]);
  assert_eq!(recorder.0.borrow().as_slice(), ["second"], "the text of the click");
}

/// A click just before the link on each of its rows, on plain text or in the indent of a wrapped row, and just
/// after the link on its last row, on plain text, does not open the link.
#[test]
fn a_click_next_to_a_wrapped_link_does_not_open_it() {
  for (text, indented) in wrapped_links() {
    let rows = link_rows(&text, indented);
    let last = rows.last().unwrap();
    let after = (last, last.x.max + 3.0);
    let before = rows.iter().map(|row| (row, row.x.min - 3.0));
    for (row, x) in before.chain([after]) {
      let what = format!("at x {x} next to {:?} at {:?} in {text:?}", row.text, row.x);
      let result = hover_and_click(&text, pos2(x, row.center().y));
      assert_ne!(result.cursor, CursorIcon::PointingHand, "the cursor {what}");
      assert!(!result.link_clicked, "the click {what}");
      assert!(result.urls.is_empty(), "{what}: {:?}", result.urls);
    }
  }
}

/// A handler that shows a `status://` link as an inline badge, and records the rows of each badge it paints.
#[derive(Default)]
struct Badge {
  painted: RefCell<Vec<Rect>>,
}

impl LinkHandler for Badge {
  fn inline_widget_size(&self, href: &str, font: &FontId) -> Option<Vec2> {
    href.starts_with("status://").then(|| Vec2::new(0.0, font.size + 4.0))
  }

  fn paint_inline_widget(&self, ui: &mut Ui, _text: &str, _href: &str, _font: &FontId, rows: &[InlineWidgetRow]) {
    for row in rows {
      ui.painter().rect_filled(row.rect, row.rect.height() / 2.0, Color32::from_rgb(40, 150, 70));
      self.painted.borrow_mut().push(row.rect);
    }
  }
}

/// A badge on a wrapped row of a list item covers its placeholder glyphs.
#[test]
fn an_inline_widget_on_a_wrapped_row_covers_its_placeholder() {
  let texts = [
    "- Some words that come before the badge, so that the badge lands on the wrapped row of this item: \
     [badgepassing](status://passing) and then text.",
    "- outer\n  - Some words that come before the badge, so that the badge lands on the wrapped row of this \
     nested item: [badgepassing](status://passing) and then text.",
  ];
  for text in texts {
    let badge = Badge::default();
    let mut fixture = Fixture::new(text);
    fixture.handler = Some(&badge);
    let frame = fixture.frame(Vec::new());
    let rows = glyph_rows(&frame.shapes, "badgepassing");
    assert_eq!(rows.len(), 1, "the badge does not wrap in {text:?}: {rows:?}");
    assert!(rows[0].row_x > 0.0, "the badge is on a wrapped row in {text:?}: {rows:?}");
    let painted = badge.painted.borrow();
    assert_eq!(painted.len(), 1, "one badge row in {text:?}: {painted:?}");
    let what = format!("the badge {:?} over its placeholder at {:?} in {text:?}", painted[0], rows[0].x);
    assert!((painted[0].min.x - rows[0].x.min).abs() < 0.01, "{what}");
    assert!((painted[0].max.x - rows[0].x.max).abs() < 0.01, "{what}");
  }
}

/// A task box sits in the slot of its placeholder, on the left of the ` ` that follows the placeholder, also when
/// the placeholder is on a wrapped row.
#[test]
fn a_task_box_sits_in_the_slot_of_its_placeholder() {
  // In a label 56 points wide, the nested item breaks after its marker, and its placeholder starts the row that
  // the item wraps onto. In a wide label, the placeholder follows the marker on the first row.
  for (width, wrapped) in [(56.0, true), (WIDTH, false)] {
    let text = "- a\n  - [x] nested\n";
    let mut fixture = Fixture::new(text);
    fixture.width = width;
    let frame = fixture.frame(Vec::new());
    let placeholder = &glyph_rows(&frame.shapes, "[x] nested")[0];
    assert_eq!(placeholder.row_x > 0.0, wrapped, "the row of the placeholder at width {width}: {placeholder:?}");
    // The slot ends at the left edge of the ` ` after the placeholder.
    let space = glyph_rows(&frame.shapes, " nested")[0].left;
    let side = fixture.ctx.global_style().spacing.icon_width;
    let mut boxes = Vec::new();
    collect_boxes(&frame.shapes, side, &mut boxes);
    assert_eq!(boxes.len(), 1, "one box at width {width}: {boxes:?}");
    assert!((boxes[0].max.x - space).abs() < 0.6, "the box {:?} ends at the ` ` at {space} at width {width}", boxes[0]);
  }
}

fn collect_boxes(shapes: &[ClippedShape], side: f32, out: &mut Vec<Rect>) {
  fn collect(shape: &Shape, side: f32, out: &mut Vec<Rect>) {
    match shape {
      Shape::Rect(r) if (r.rect.width() - side).abs() < 0.01 && (r.rect.height() - side).abs() < 0.01 => {
        out.push(r.rect)
      }
      Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, side, out)),
      _ => {}
    }
  }
  shapes.iter().for_each(|clipped| collect(&clipped.shape, side, out));
}

/// A selection from a word on a wrapped row of a list item to a word on the next row copies those words.
#[test]
fn a_selection_on_wrapped_rows_of_a_list_item_copies_the_selected_text() {
  let text = "- Plain text that is long enough to wrap onto the next row of the label, where the words alpha \
              bravo charlie sit, and then onto a third row with delta echo foxtrot golf hotel india juliet kilo \
              lima mike.";
  let mut fixture = Fixture::new(text);
  fixture.selectable = true;
  let first = fixture.frame(Vec::new());
  let start = &glyph_rows(&first.shapes, "bravo")[0];
  let end = &glyph_rows(&first.shapes, "kilo")[0];
  assert!(start.row_x > 0.0 && end.row_x > 0.0, "the words are on wrapped rows: {start:?} {end:?}");
  assert!(start.baseline < end.baseline, "the words are on two rows: {start:?} {end:?}");
  let click = |pos: Pos2, modifiers: Modifiers| {
    let button = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers };
    fixture.frame(vec![Event::ModifiersChanged(modifiers), Event::PointerMoved(pos)]);
    fixture.frame(vec![Event::ModifiersChanged(modifiers), button(true)]);
    fixture.frame(vec![Event::ModifiersChanged(modifiers), button(false)]);
  };
  click(pos2(start.x.min + 1.0, start.center().y), Modifiers::NONE);
  click(pos2(end.x.max - 1.0, end.center().y), Modifiers::SHIFT);
  let copied = fixture.frame(vec![Event::ModifiersChanged(Modifiers::NONE), Event::Copy]).copied;
  let copied = copied.expect("a selection to copy");
  assert_eq!(
    copied,
    "bravo charlie sit, and then onto a third row with delta echo foxtrot golf hotel india juliet kilo"
  );
}

/// The x of the first glyph after the first `needle` on its last row, on the screen, or `None` when `needle`
/// ends its row.
fn x_after(shapes: &[ClippedShape], needle: &str) -> Option<f32> {
  let texts = text_shapes(shapes);
  let shape = texts.iter().find(|t| t.galley.text().contains(needle)).unwrap_or_else(|| panic!("no {needle:?}"));
  let galley = &shape.galley;
  let byte = galley.text().find(needle).unwrap();
  let end = galley.text()[..byte].chars().count() + needle.chars().count();
  let mut row_start = 0;
  for row in &galley.rows {
    let row_end = row_start + row.glyphs.len();
    if end <= row_end {
      return row.glyphs.get(end - row_start).map(|glyph| shape.pos.x + row.pos.x + glyph.pos.x);
    }
    row_start += row.char_count_including_newline().0;
  }
  None
}

/// What a sweep of the pointer over a link gives.
struct Sweep {
  /// The row and the x of each point on the link where a hover does not give the pointing hand and the underline,
  /// or a click does not open the link.
  dead: Vec<(usize, f32)>,
  /// The x of each point just next to the link where a hover or a click reaches the link.
  outside: Vec<f32>,
}

/// Sweep the pointer over each row of the link `needle` in a label of `text`, from the left edge of its glyphs to
/// the right edge, in steps of a quarter of a point. A step lands on each whole point. Then hover and click just
/// before the link on each row, and just after it and the start of the plain text after it on its last row. The
/// link wraps over `rows` rows.
fn sweep(text: &str, needle: &str, width: f32, pixels_per_point: f32, rows: usize) -> Sweep {
  let mut fixture = Fixture::new(text);
  fixture.width = width;
  fixture.ctx.set_pixels_per_point(pixels_per_point);
  let first = fixture.frame(Vec::new());
  let link_rows = glyph_rows(&first.shapes, needle);
  let after = x_after(&first.shapes, needle);
  assert_eq!(link_rows.len(), rows, "the rows of the link in {text:?} at width {width}: {link_rows:?}");
  let link_color = fixture.ctx.global_style().visuals.hyperlink_color;
  // Hover `pos` and click there. Returns whether the hover and the click reach the link.
  let hover_and_click = |pos: Pos2| {
    let hovered = fixture.frame(vec![Event::PointerMoved(pos)]);
    let button =
      |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    fixture.frame(vec![button(true)]);
    let clicked = fixture.frame(vec![button(false)]);
    let hover = hovered.cursor == CursorIcon::PointingHand && !underlines(&hovered.shapes, link_color).is_empty();
    let click = clicked.link_clicked && clicked.urls == ["https://example.com"];
    (hover, click)
  };
  let mut dead = Vec::new();
  let mut outside = Vec::new();
  for (index, row) in link_rows.iter().enumerate() {
    let y = row.center().y;
    let start = (row.x.min * 4.0).ceil() as i32;
    let end = (row.x.max * 4.0).floor() as i32;
    for x in (start..=end).map(|quarter| quarter as f32 / 4.0) {
      if hover_and_click(pos2(x, y)) != (true, true) {
        dead.push((index, x));
      }
    }
    let before = row.x.min - 0.25;
    if hover_and_click(pos2(before, y)) != (false, false) {
      outside.push(before);
    }
  }
  // Just past the right edge of the link and the start of the plain text after it, which can overlap.
  let last = link_rows.last().unwrap();
  let after = after.map_or(last.x.max, |after| after.max(last.x.max)) + 0.25;
  if hover_and_click(pos2(after, last.center().y)) != (false, false) {
    outside.push(after);
  }
  Sweep { dead, outside }
}

/// Asserts that each x on the link `needle` in a label of `text`, at each of `scales` pixels per point, reaches the
/// link, and that an x just next to it does not. Says how many x are dead, and how many of them are on a whole
/// point.
fn assert_each_x_reaches_the_link(text: &str, needle: &str, width: f32, scales: &[f32], rows: usize) {
  let mut failures = Vec::new();
  for &pixels_per_point in scales {
    let Sweep { dead, outside } = sweep(text, needle, width, pixels_per_point, rows);
    let whole = dead.iter().filter(|(_, x)| x.fract() == 0.0).count();
    if !dead.is_empty() || !outside.is_empty() {
      failures.push(format!(
        "at {pixels_per_point} pixels per point, {} dead x, {whole} of them on a whole point: {dead:?}; \
         reached from next to the link: {outside:?}",
        dead.len(),
      ));
    }
  }
  assert!(failures.is_empty(), "the link in {text:?} at width {width}:\n{}", failures.join("\n"));
}

/// Each x on a link that starts the row that a list item wraps onto reaches the link, also between two of its
/// letters. egui rounds the x of a glyph to a pixel but not its width, and the wrap indent is a fraction of a
/// point, so a whole point can fall between two glyphs.
#[test]
fn each_x_on_a_link_at_the_start_of_a_wrapped_row_reaches_the_link() {
  let text = "- aaaa bbbb cccc dddd eeee ffff gggg hhhh iiii jjjj kkkk llll mmmm nnnn oooo \
              [linkatstart here](https://example.com) zz";
  let shapes = Fixture::new(text).frame(Vec::new()).shapes;
  let rows = glyph_rows(&shapes, "oooo linkatstart here zz");
  assert_eq!(rows.len(), 2, "the link starts a wrapped row: {rows:?}");
  assert!(rows[1].row_x > 0.0 && rows[1].text == "linkatstart here zz", "the wrapped row: {rows:?}");
  assert_each_x_reaches_the_link(text, "linkatstart here", WIDTH, &[1.0], 1);
}

/// Each x on each row of a link that wraps over three rows of a list item reaches the link.
#[test]
fn each_x_on_a_link_over_three_rows_reaches_the_link() {
  let text = format!("- A link that wraps: [{LINK_TEXT}](https://example.com) and then plain text.");
  assert_each_x_reaches_the_link(&text, LINK_TEXT, 200.0, &[1.0], 3);
}

/// Each x on each row of a link that wraps in a paragraph reaches the link, at 1, 1.25 and 1.5 pixels per point.
#[test]
fn each_x_on_an_unindented_link_reaches_the_link_at_each_scale() {
  let text = format!("A link that wraps: [{LINK_TEXT}](https://example.com) and then plain text.");
  assert_each_x_reaches_the_link(&text, LINK_TEXT, WIDTH, &[1.0, 1.25, 1.5], 2);
}

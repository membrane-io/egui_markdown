//! The blocks of a document get the space and the x that GitHub gives them: an HTML block, the paragraphs of a
//! footnote, a quote in a list item, and a block on the line of a list marker.

use egui::{pos2, vec2, Context, Id, Pos2, RawInput, Rect, Shape};
use egui_markdown::MarkdownLabel;

/// A row of text that the label painted, in screen coordinates.
struct PaintedRow {
  text: String,
  rect: Rect,
  /// X of each glyph.
  xs: Vec<f32>,
}

/// What the label paints for a document.
struct Painted {
  rows: Vec<PaintedRow>,
  /// The vertical lines, such as the bar of a quote.
  bars: Vec<[Pos2; 2]>,
  /// The backgrounds of the code blocks.
  code: Vec<Rect>,
}

impl Painted {
  /// The first row that holds `needle`.
  #[track_caller]
  fn row(&self, needle: &str) -> &PaintedRow {
    self.rows.iter().find(|row| row.text.contains(needle)).unwrap_or_else(|| {
      let rows: Vec<&str> = self.rows.iter().map(|row| row.text.as_str()).collect();
      panic!("no row holds {needle:?}, the rows: {rows:?}")
    })
  }

  /// The space between the bottom of the row of `above` and the top of the row of `below`.
  #[track_caller]
  fn gap(&self, above: &str, below: &str) -> f32 {
    self.row(below).rect.top() - self.row(above).rect.bottom()
  }

  /// The x of the first glyph of `needle` in its row.
  #[track_caller]
  fn x_of(&self, needle: &str) -> f32 {
    let row = self.row(needle);
    let at = row.text.find(needle).unwrap();
    row.xs[row.text[..at].chars().count()]
  }

  /// The row after the first row that holds `needle`.
  #[track_caller]
  fn row_after(&self, needle: &str) -> &PaintedRow {
    let index = self.rows.iter().position(|row| row.text.contains(needle)).unwrap();
    &self.rows[index + 1]
  }
}

/// What the label paints for `md`, `width` wide, on the second frame, which uses the caches of the first.
fn paint(md: &str, width: f32, scroll_code_blocks: bool) -> Painted {
  let ctx = Context::default();
  let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 800.0));
  let mut shapes = Vec::new();
  for _ in 0..2 {
    let mut output = ctx.run_ui(RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
      MarkdownLabel::new(Id::NULL.with("block_layout"), md).scroll_code_blocks(scroll_code_blocks).show(ui);
    });
    output.textures_delta.clear();
    shapes = output.shapes;
  }
  let code_bg = ctx.global_style().visuals.code.bg_color;
  let mut painted = Painted { rows: Vec::new(), bars: Vec::new(), code: Vec::new() };
  let mut stack: Vec<Shape> = shapes.into_iter().rev().map(|s| s.shape).collect();
  while let Some(shape) = stack.pop() {
    match shape {
      Shape::Vec(inner) => stack.extend(inner.into_iter().rev()),
      Shape::Rect(r) if r.fill == code_bg => painted.code.push(r.rect),
      Shape::LineSegment { points, .. } if points[0].x == points[1].x => painted.bars.push(points),
      Shape::Text(t) => {
        for row in &t.galley.rows {
          painted.rows.push(PaintedRow {
            text: row.glyphs.iter().map(|g| g.chr).collect(),
            rect: row.rect().translate(t.pos.to_vec2()),
            xs: row.glyphs.iter().map(|g| t.pos.x + row.pos.x + g.pos.x).collect(),
          });
        }
      }
      _ => {}
    }
  }
  painted
}

/// The space between two paragraphs.
fn paragraph_gap() -> f32 {
  paint("First.\n\nSecond.\n", 400.0, false).gap("First.", "Second.")
}

/// An HTML block shows as written, as a block of its own: the space between two paragraphs is above and below it,
/// as on GitHub.
#[test]
fn an_html_block_has_the_space_of_a_block_around_it() {
  let gap = paragraph_gap();
  let painted = paint("A paragraph:\n\n<div>\nA div.\n</div>\n\nText after.\n", 400.0, false);
  assert_eq!(painted.row("A paragraph:").text, "A paragraph:", "the HTML block starts a row");
  assert!((painted.gap("A paragraph:", "<div>") - gap).abs() < 0.5, "the space above the HTML block");
  assert!((painted.gap("</div>", "Text after.") - gap).abs() < 0.5, "the space below the HTML block");
}

/// The paragraphs of a footnote have the space between two paragraphs, as on GitHub.
#[test]
fn the_paragraphs_of_a_footnote_have_the_space_between_paragraphs() {
  let gap = paragraph_gap();
  let painted = paint("Text[^a].\n\n[^a]: The first paragraph.\n\n    The second paragraph.\n", 400.0, false);
  assert!(!painted.row("The first paragraph.").text.contains("second"), "the second paragraph starts a row");
  let between = painted.gap("The first paragraph.", "The second paragraph.");
  assert!((between - gap).abs() < 0.5, "the paragraphs are {between} apart, two paragraphs {gap}");
}

/// The rows that a task item wraps onto start at the x of its text, after the box, as the rows of an item without a
/// box do.
#[test]
fn a_wrapped_task_item_lines_up_with_its_text() {
  let md = "- [ ] A task with text that is long enough to wrap onto a second row\n- [x] Done\n";
  let painted = paint(md, 260.0, false);
  let text_x = painted.x_of("A task");
  let wrapped = painted.row_after("A task");
  assert!(!wrapped.text.contains("Done"), "the task wraps, the rows: {:?}", wrapped.text);
  // egui rounds the x of each glyph to a pixel.
  assert!(
    (wrapped.xs[0] - text_x).abs() < 1.0,
    "the wrapped row {:?} starts at x {}, and the text of the task at x {text_x}",
    wrapped.text,
    wrapped.xs[0]
  );
}

/// The x of the bar of a quote, and of the text in it, from the x of the text before the quote: `Text.` in
/// `Text.\n\n> Quote.`.
fn quote_offsets() -> (f32, f32) {
  let painted = paint("Text.\n\n> Quote.\n", 400.0, false);
  let [bar] = painted.bars[..] else { panic!("one bar, got {:?}", painted.bars) };
  let text_x = painted.x_of("Text.");
  (bar[0].x - text_x, painted.x_of("Quote.") - text_x)
}

/// A quote in a list item starts at the x of the item text, as on GitHub: its bar and its text are as far from the
/// item text as a quote at the top level is from the text before it. A code block in the quote starts at the x of
/// the text of the quote.
#[test]
fn a_quote_in_a_list_item_starts_at_the_item_text() {
  let (bar_offset, text_offset) = quote_offsets();
  for (md, item) in [
    ("- An item.\n\n  > A quote in the item.\n", "An item."),
    ("1. An item.\n\n   > A quote in the item.\n", "An item."),
    ("- Outer.\n  - An item.\n\n    > A quote in the item.\n", "An item."),
    ("- An item.\n\n  > A quote in the item.\n  >\n  > ```\n  > code\n  > ```\n", "An item."),
  ] {
    for scroll in [false, true] {
      let painted = paint(md, 400.0, scroll);
      let item_x = painted.x_of(item);
      let [bar] = painted.bars[..] else { panic!("{md:?}: one bar, got {:?}", painted.bars) };
      let quote_x = painted.x_of("A quote");
      assert!(
        (bar[0].x - item_x - bar_offset).abs() < 1.0,
        "{md:?}, scroll {scroll}: the bar is at x {}, the item text at x {item_x}",
        bar[0].x
      );
      assert!(
        (quote_x - item_x - text_offset).abs() < 1.0,
        "{md:?}, scroll {scroll}: the quote text is at x {quote_x}, the item text at x {item_x}"
      );
      assert_eq!(painted.code.len(), md.matches("```").count() / 2, "{md:?}, scroll {scroll}: the code blocks");
      if let Some(code) = painted.code.first() {
        assert!(
          (code.min.x - quote_x).abs() < 1.0,
          "{md:?}, scroll {scroll}: the code block is at x {}, the quote text at x {quote_x}",
          code.min.x
        );
      }
    }
  }
}

impl Painted {
  /// The rect of the row of the `n`th bullet, from 0, and the x of the bullet.
  #[track_caller]
  fn bullet(&self, n: usize) -> (Rect, f32) {
    let bullets = self
      .rows
      .iter()
      .flat_map(|row| row.text.chars().zip(&row.xs).filter(|(c, _)| *c == '•').map(|(_, x)| (row.rect, *x)));
    bullets.clone().nth(n).unwrap_or_else(|| panic!("{} bullets", bullets.count()))
  }
}

/// A quote on the line of a list marker, as in `- > quote`, starts on the row of the bullet, at the x of the item
/// text, as on GitHub. The bullet gets no row of its own.
#[test]
fn a_quote_on_the_marker_line_starts_on_the_row_of_the_bullet() {
  let (bar_offset, text_offset) = quote_offsets();
  let item_x = paint("- Text.\n", 400.0, false).x_of("Text.");
  let painted = paint("- > A quote on the marker line.\n", 400.0, false);
  let (bullet_row, _) = painted.bullet(0);
  let quote_row = painted.row("A quote").rect;
  assert!(
    (bullet_row.center().y - quote_row.center().y).abs() < 0.5,
    "the bullet is on the row {bullet_row:?}, and the quote on the row {quote_row:?}"
  );
  let [bar] = painted.bars[..] else { panic!("one bar, got {:?}", painted.bars) };
  assert!((bar[0].x - item_x - bar_offset).abs() < 1.0, "the bar is at x {}, the item text at x {item_x}", bar[0].x);
  let quote_x = painted.x_of("A quote");
  assert!((quote_x - item_x - text_offset).abs() < 1.0, "the quote is at x {quote_x}, the item text at x {item_x}");
}

/// A code block on the line of a list marker, as in `` - ```rust ``, starts on the row of the bullet, at the x of the
/// item text, as on GitHub: the bullet is on the row of the first line of code, left of the block. The block has
/// the space of a block above it, and so the item is as far from the item before it as an item that starts with a
/// paragraph and has a code block after it.
#[test]
fn a_code_block_on_the_marker_line_starts_on_the_row_of_the_bullet() {
  let item_x = paint("- Text.\n", 400.0, false).x_of("Text.");
  let md = "- An item.\n- ```\n  let x = 1;\n  let y = 2;\n  ```\n- The next item.\n";
  for scroll in [false, true] {
    let painted = paint(md, 400.0, scroll);
    let [code] = painted.code[..] else { panic!("scroll {scroll}: one code block, got {:?}", painted.code) };
    let (bullet_row, bullet_x) = painted.bullet(1);
    let first_line = painted.row("let x").rect;
    assert!(
      (bullet_row.bottom() - first_line.bottom()).abs() < 1.0,
      "scroll {scroll}: the bullet is on the row {bullet_row:?}, and the first line of code on the row {first_line:?}"
    );
    assert!(bullet_x < code.min.x, "scroll {scroll}: the bullet at x {bullet_x} is in the code block {code:?}");
    assert!((code.min.x - item_x).abs() < 1.0, "scroll {scroll}: the code block {code:?}, the item text at x {item_x}");
    let above = code.top() - painted.row("An item.").rect.bottom();
    let below = painted.row("The next item.").rect.top() - code.bottom();
    assert!(
      (above - below).abs() < 1.0,
      "scroll {scroll}: the block is {above} below the item before, {below} above the next"
    );
  }
}

/// The items of a loose list, with a blank line between them, have the space between two paragraphs between them,
/// as on GitHub. The items of a tight list have none.
#[test]
fn the_items_of_a_loose_list_have_the_space_between_paragraphs() {
  let gap = paragraph_gap();
  let tight = paint("- One\n- Two\n", 400.0, false).gap("One", "Two");
  assert!(tight.abs() < 0.5, "the items of a tight list are {tight} apart");
  for (md, above, below) in [
    ("- One\n\n- Two\n", "One", "Two"),
    ("1. One\n\n2. Two\n", "One", "Two"),
    ("- [ ] One\n\n- [x] Two\n", "One", "Two"),
    ("- One\n\n  More of one.\n\n- Two\n", "More of one.", "Two"),
    ("- Outer\n\n  - One\n\n  - Two\n", "One", "Two"),
    ("- Outer\n\n  - One\n\n  - Two\n", "Outer", "One"),
    ("> - One\n>\n> - Two\n", "One", "Two"),
  ] {
    let between = paint(md, 400.0, false).gap(above, below);
    assert!((between - gap).abs() < 0.5, "{md:?}: {above:?} and {below:?} are {between} apart, two paragraphs {gap}");
  }
}

/// The rows that the first line of a code block on the line of a list marker wraps onto start at the code of the
/// line, past the left padding of the block, as the wrapped rows of a code block after the item text do.
#[test]
fn a_wrapped_first_line_of_a_code_block_on_the_marker_line_keeps_its_padding() {
  let md = "- ```\n  long first line of code that wraps around at a narrow width for sure yes\n  ```\n";
  let painted = paint(md, 260.0, false);
  let code_x = painted.x_of("long");
  let wrapped = painted.row_after("long");
  assert!(
    (wrapped.xs[0] - code_x).abs() < 1.0,
    "the wrapped row {:?} starts at x {}, and the code of its line at x {code_x}",
    wrapped.text,
    wrapped.xs[0]
  );
}

/// An HTML block that starts an item of a tight list starts on the row of the marker, with no space above the item,
/// as on GitHub. Only a paragraph that starts an item makes the list loose.
#[test]
fn an_html_block_that_starts_a_tight_list_item_keeps_the_list_tight() {
  for (md, above, below) in [("- a\n- <div>x</div>\n- c\n", "a", "<div>"), ("- a\n- <!-- c -->\n- d\n", "a", "<!--")] {
    let painted = paint(md, 400.0, false);
    let between = painted.gap(above, below);
    assert!(between.abs() < 0.5, "{md:?}: {above:?} and {below:?} are {between} apart");
    assert!(painted.row(below).text.starts_with('•'), "{md:?}: the HTML block is on the row of its bullet");
  }
}

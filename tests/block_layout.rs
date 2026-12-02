//! The blocks of a document get the space and the x that GitHub gives them: an HTML block, the paragraphs of a
//! footnote, a quote in a list item, and a block on the line of a list marker.

use egui::{pos2, vec2, Context, Id, Pos2, RawInput, Rect, Shape};
use egui_markdown::MarkdownLabel;

/// A row of text that the label painted, in screen coordinates.
struct PaintedRow {
  text: String,
  rect: Rect,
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

//! A code block has the same space above and below it with `scroll_code_blocks` on and off, and that space is the
//! space between a paragraph and a table.

use egui::{pos2, vec2, Context, Id, RawInput, Rect, Shape, UiBuilder, Vec2};
use egui_markdown::MarkdownLabel;

const CODE: &str = "```rust\nfn main() {}\n```";
const TABLE: &str = "| a | b |\n|---|---|\n| 1 | 2 |";

/// The space that the label gets.
const MAX_RECT: Rect = Rect { min: pos2(20.0, 20.0), max: pos2(380.0, 780.0) };

/// A name, the markdown, and the gaps to measure: `(block, above)` is the gap above the code block with index
/// `block`, or below it when `above` is false.
type Case = (&'static str, String, &'static [(usize, bool)]);

fn cases() -> Vec<Case> {
  vec![
    ("paragraph, code", format!("Text.\n\n{CODE}"), &[(0, true)]),
    ("code, paragraph", format!("{CODE}\n\nText."), &[(0, false)]),
    ("code, code", format!("{CODE}\n\n{CODE}"), &[(0, false), (1, true)]),
    ("code, list", format!("{CODE}\n\n- An item"), &[(0, false)]),
    (
      "code in a list item",
      "- An item\n\n  ```rust\n  fn main() {}\n  ```\n- Next item".to_owned(),
      &[(0, true), (0, false)],
    ),
    (
      "code, code in a list item",
      "- An item\n\n  ```rust\n  fn main() {}\n  ```\n\n  ```rust\n  fn main() {}\n  ```".to_owned(),
      &[(0, false), (1, true)],
    ),
    (
      "code in a quote",
      "> A quote.\n>\n> ```rust\n> fn main() {}\n> ```\n>\n> More.".to_owned(),
      &[(0, true), (0, false)],
    ),
    (
      "code, code in a quote",
      "> ```rust\n> fn main() {}\n> ```\n>\n> ```rust\n> fn main() {}\n> ```".to_owned(),
      &[(0, false), (1, true)],
    ),
    ("heading, code", format!("# Heading\n\n{CODE}"), &[(0, true)]),
    ("code, table", format!("{CODE}\n\n{TABLE}"), &[(0, false)]),
  ]
}

/// What the label painted, in screen coordinates.
#[derive(Default)]
struct Painted {
  /// The rect of each code block background, from top to bottom.
  code: Vec<Rect>,
  /// Each other rect, such as the outline of a table, and each row of text with a glyph that is not a space.
  others: Vec<Rect>,
}

fn collect(shape: &Shape, code_fill: egui::Color32, painted: &mut Painted) {
  match shape {
    Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect(shape, code_fill, painted)),
    Shape::Rect(rect) if rect.fill == code_fill => painted.code.push(rect.rect),
    Shape::Rect(rect) => painted.others.push(rect.rect),
    Shape::Text(text) => {
      for row in &text.galley.rows {
        if row.glyphs.iter().any(|g| !g.chr.is_whitespace()) {
          painted.others.push(row.rect().translate(text.pos.to_vec2()));
        }
      }
    }
    _ => {}
  }
}

/// Run two frames of `md` in [`MAX_RECT`], and return what the second frame painted.
fn paint(md: &str, scroll: bool) -> Painted {
  let ctx = Context::default();
  let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 800.0));
  let mut painted = Painted::default();
  for _ in 0..2 {
    let mut output = ctx.run_ui(RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
      let mut child = ui.new_child(UiBuilder::new().max_rect(MAX_RECT));
      MarkdownLabel::new(Id::NULL.with("gap"), md).scroll_code_blocks(scroll).show(&mut child);
    });
    output.textures_delta.clear();
    painted = Painted::default();
    let code_fill = ctx.global_style().visuals.code.bg_color;
    for clipped in &output.shapes {
      collect(&clipped.shape, code_fill, &mut painted);
    }
  }
  // The galley path paints the border of a code block as a second rect.
  painted.others.retain(|other| !painted.code.contains(other));
  painted.code.sort_by(|a, b| a.min.y.total_cmp(&b.min.y));
  painted.code.dedup();
  painted
}

/// The space between the code block `block` and the nearest thing that the label painted above it, or below it.
fn gap(painted: &Painted, block: usize, above: bool) -> f32 {
  let code = painted.code[block];
  let others = painted.others.iter().chain(painted.code.iter().filter(|&&other| other != code));
  if above {
    let bottom = others.map(|r| r.max.y).filter(|&y| y <= code.min.y + 0.5).fold(f32::NEG_INFINITY, f32::max);
    code.min.y - bottom
  } else {
    let top = others.map(|r| r.min.y).filter(|&y| y >= code.max.y - 0.5).fold(f32::INFINITY, f32::min);
    top - code.max.y
  }
}

/// The space between a paragraph and a table: the space that the label puts between two blocks.
fn block_gap() -> f32 {
  let painted = paint(&format!("Text.\n\n{TABLE}"), false);
  let text = painted.others.iter().min_by(|a, b| a.min.y.total_cmp(&b.min.y)).unwrap();
  let table = painted.others.iter().filter(|r| r.min.y > text.max.y).min_by(|a, b| a.min.y.total_cmp(&b.min.y));
  table.unwrap().min.y - text.max.y
}

#[test]
fn a_code_block_has_the_block_gap_in_both_modes() {
  let expected = block_gap();
  let mut failures = Vec::new();
  for (name, md, gaps) in cases() {
    let galley = paint(&md, false);
    let scroll = paint(&md, true);
    for &(block, above) in gaps {
      let side = if above { "above" } else { "below" };
      let (in_galley, in_scroll) = (gap(&galley, block, above), gap(&scroll, block, above));
      println!("{name}: {side} code block {block}: galley {in_galley}, scroll {in_scroll}, block gap {expected}");
      if (in_galley - in_scroll).abs() > 0.5 || (in_galley - expected).abs() > 0.5 {
        failures.push(format!(
          "{name}: the gap {side} code block {block} is {in_galley} in the galley and {in_scroll} in a scroll \
           area, not {expected}"
        ));
      }
    }
  }
  assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The height that `show` allocates in one frame of `md` in a child `Ui` of `size`, and the size that
/// `calculate_size` measures in the same frame.
fn heights(ctx: &Context, md: &str, scroll: bool, size: Vec2) -> (f32, Vec2) {
  let screen = Rect::from_min_size(pos2(0.0, 0.0), size);
  let label = || MarkdownLabel::new(Id::NULL.with("gap"), md).scroll_code_blocks(scroll).hug_content(true);
  let (mut shown, mut measured) = (0.0, Vec2::ZERO);
  let mut output = ctx.run_ui(RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
    let mut child = ui.new_child(UiBuilder::new().max_rect(screen));
    measured = label().calculate_size(&mut child);
    let top = child.min_rect().bottom();
    label().show(&mut child);
    shown = child.min_rect().bottom() - top;
  });
  output.textures_delta.clear();
  (shown, measured)
}

#[test]
fn calculate_size_measures_the_gaps_of_a_code_block() {
  for (name, md, _) in cases() {
    for scroll in [false, true] {
      let ctx = Context::default();
      let mut result = (0.0, Vec2::ZERO);
      for _ in 0..2 {
        result = heights(&ctx, &md, scroll, vec2(400.0, 800.0));
      }
      let (shown, measured) = result;
      assert!((measured.y - shown).abs() < 0.5, "{name}, scroll {scroll}: measured {measured:?}, shown {shown}");
    }
  }
}

/// A code block outside the view, and the gaps around it, keep their height.
#[test]
fn a_culled_code_block_keeps_its_gaps() {
  for (name, md, _) in cases() {
    let md = format!("{}{md}\n\nText after.", "Paragraph.\n\n".repeat(60));
    for scroll in [false, true] {
      let ctx = Context::default();
      let mut seen = 0.0;
      for _ in 0..2 {
        seen = heights(&ctx, &md, scroll, vec2(400.0, 4000.0)).0;
      }
      // The view shows only the top of the label, so the second frame culls each block.
      let mut culled = 0.0;
      for _ in 0..2 {
        culled = heights(&ctx, &md, scroll, vec2(400.0, 100.0)).0;
      }
      assert_eq!(culled, seen, "{name}, scroll {scroll}");
    }
  }
}

/// The gap follows `Spacing::item_spacing`, also when the label has a cached layout.
#[test]
fn a_code_block_follows_the_item_spacing() {
  let md = format!("{CODE}\n\n{CODE}");
  let ctx = Context::default();
  let mut gaps = Vec::new();
  for item_spacing in [4.0, 10.0] {
    ctx.all_styles_mut(|style| style.spacing.item_spacing.y = item_spacing);
    let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 800.0));
    let mut painted = Painted::default();
    for _ in 0..2 {
      let mut output = ctx.run_ui(RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
        MarkdownLabel::new(Id::NULL.with("spacing"), &md).show(ui);
      });
      output.textures_delta.clear();
      painted = Painted::default();
      let code_fill = ctx.global_style().visuals.code.bg_color;
      for clipped in &output.shapes {
        collect(&clipped.shape, code_fill, &mut painted);
      }
    }
    painted.code.sort_by(|a, b| a.min.y.total_cmp(&b.min.y));
    painted.code.dedup();
    gaps.push(painted.code[1].min.y - painted.code[0].max.y);
  }
  assert_eq!(gaps[1] - gaps[0], 6.0, "gaps {gaps:?}");
}

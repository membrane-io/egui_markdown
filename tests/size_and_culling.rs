//! `calculate_size` measures what `show` renders, without painting.

use egui::{vec2, Context, Id, RawInput, Rect, UiBuilder, Vec2};
use egui_markdown::MarkdownLabel;

const WITH_BLOCKS: &str = "Intro paragraph.\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n> A quote.\n\nOutro.";

/// Run one frame of `f` in a child Ui over a screen of `size`, and return every string painted as text.
fn frame(ctx: &Context, size: Vec2, mut f: impl FnMut(&mut egui::Ui)) -> Vec<String> {
  let screen = Rect::from_min_size(egui::pos2(0.0, 0.0), size);
  let mut output = ctx.run_ui(RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
    let mut child = ui.new_child(UiBuilder::new().max_rect(screen));
    f(&mut child);
  });
  output.textures_delta.clear();
  let mut painted = Vec::new();
  for clipped in &output.shapes {
    collect(&clipped.shape, &mut painted);
  }
  painted
}

fn collect(shape: &egui::epaint::Shape, out: &mut Vec<String>) {
  match shape {
    egui::epaint::Shape::Text(t) => out.push(t.galley.text().to_owned()),
    egui::epaint::Shape::Vec(v) => v.iter().for_each(|s| collect(s, out)),
    _ => {}
  }
}

#[test]
fn calculate_size_matches_what_show_allocates() {
  let ctx = Context::default();
  let screen = vec2(500.0, 800.0);
  let label = || MarkdownLabel::new(Id::NULL.with("size"), WITH_BLOCKS).hug_content(true);
  let mut measured = Vec2::ZERO;
  let mut shown = Vec2::ZERO;
  for _ in 0..2 {
    frame(&ctx, screen, |ui| {
      measured = label().calculate_size(ui);
      let top = ui.min_rect().bottom();
      label().show(ui);
      shown = vec2(ui.min_rect().width(), ui.min_rect().bottom() - top);
    });
  }
  assert!((measured.y - shown.y).abs() < 0.5, "measured {measured:?}, shown {shown:?}");

  let mut text_only = Vec2::ZERO;
  frame(&ctx, screen, |ui| {
    text_only = MarkdownLabel::new(Id::NULL.with("text"), "Intro paragraph.").calculate_size(ui)
  });
  assert!(measured.y > text_only.y + 40.0, "the table and the quote must count: {measured:?} vs {text_only:?}");
}

/// A caller sizes a chip or a button to the text, so the measured width is the width of the text, as it
/// was before the measure ran the render of `show`.
#[test]
fn calculate_size_measures_the_width_of_the_text() {
  let ctx = Context::default();
  let mut short = Vec2::ZERO;
  let mut long = Vec2::ZERO;
  for _ in 0..2 {
    frame(&ctx, vec2(500.0, 800.0), |ui| {
      short = MarkdownLabel::new(Id::NULL.with("short"), "Fix it").calculate_size(ui);
      long = MarkdownLabel::new(Id::NULL.with("long"), "Fix it, and then fix the next thing").calculate_size(ui);
    });
  }
  assert!(short.x > 0.0 && short.x < 100.0, "a short label measured {short:?}");
  assert!(long.x > short.x && long.x < 500.0, "a longer label measured {long:?}");
}

#[test]
fn calculate_size_paints_nothing() {
  let ctx = Context::default();
  let painted = frame(&ctx, vec2(500.0, 800.0), |ui| {
    MarkdownLabel::new(Id::NULL.with("size"), WITH_BLOCKS).calculate_size(ui);
  });
  assert!(painted.is_empty(), "painted {painted:?}");
}

/// A caller can measure several labels under one id in a frame, as a row of chips that each measure
/// their text does. The measures must not share widget ids, which egui reports as a clash.
#[test]
fn two_measures_under_one_id_do_not_clash() {
  let ctx = Context::default();
  let mut painted = Vec::new();
  for _ in 0..2 {
    painted = frame(&ctx, vec2(500.0, 800.0), |ui| {
      MarkdownLabel::new(Id::NULL, WITH_BLOCKS).calculate_size(ui);
      MarkdownLabel::new(Id::NULL, "| x | y |\n|---|---|\n| a much longer cell | 2 |").calculate_size(ui);
    });
  }
  assert!(!painted.iter().any(|t| t.contains("🔥")), "egui reported an id clash: {painted:?}");
}

/// The rect of a frame with a margin around the label, after one frame that is a sizing pass or a normal pass.
fn framed_rect(ctx: &Context, md: &str, sizing_pass: bool) -> Rect {
  let mut rect = Rect::NOTHING;
  frame(ctx, vec2(300.0, 600.0), |ui| {
    let builder = if sizing_pass { UiBuilder::new().sizing_pass() } else { UiBuilder::new() };
    let framed = egui::Frame::new().inner_margin(8).show(&mut ui.new_child(builder), |ui| {
      MarkdownLabel::new(Id::NULL.with(md), md).hug_content(true).show(ui);
    });
    rect = framed.response.rect;
  });
  rect
}

#[test]
fn a_sizing_pass_measures_the_size_of_a_table() {
  let one_table = "Text before\n\n| a | b |\n|---|---|\n| 1 | 2 |\n| 3 | 4 |\n";
  let two_tables = "| a | b |\n|---|---|\n| 1 | 2 |\n\nText between\n\n| c | d |\n|---|---|\n| 3 | 4 |\n";
  for md in [one_table, two_tables] {
    let ctx = Context::default();
    assert_eq!(framed_rect(&ctx, md, true), framed_rect(&ctx, md, false), "{md:?}");
  }
}

/// A table outside the view takes the height of its last render, unless the sizes in `Visuals::table` changed.
#[test]
fn a_culled_table_follows_the_table_style() {
  let md = format!("{}| a | b |\n|---|---|\n| 1 | 2 |\n", "Intro.\n\n".repeat(40));
  let height = |ctx: &Context| {
    let mut height = 0.0;
    frame(ctx, vec2(300.0, 100.0), |ui| {
      let top = ui.min_rect().top();
      MarkdownLabel::new(Id::NULL.with("culled"), &md).show(ui);
      height = ui.min_rect().bottom() - top;
    });
    height
  };
  let wider_margins = |ctx: &Context| ctx.all_styles_mut(|s| s.visuals.table.cell_margin = egui::Margin::same(20));

  let ctx = Context::default();
  height(&ctx);
  height(&ctx);
  wider_margins(&ctx);
  let culled = height(&ctx);

  let fresh = Context::default();
  wider_margins(&fresh);
  height(&fresh);
  assert_eq!(culled, height(&fresh));
}

/// The height that `calculate_size` measures and the height that `show` allocates for `md`.
fn measured_and_shown(ctx: &Context, md: &str, scroll: bool) -> (f32, f32) {
  let label = || MarkdownLabel::new(Id::NULL.with(md), md).scroll_code_blocks(scroll);
  let mut measured = 0.0;
  let mut shown = 0.0;
  for _ in 0..2 {
    frame(ctx, vec2(300.0, 600.0), |ui| {
      measured = label().calculate_size(ui).y;
      let top = ui.min_rect().bottom();
      label().show(ui);
      shown = ui.min_rect().bottom() - top;
    });
  }
  (measured, shown)
}

/// An empty code block has the height of a code block with one line, in the measure and in the render.
#[test]
fn an_empty_code_block_has_the_height_of_a_one_line_block() {
  for scroll in [false, true] {
    let ctx = Context::default();
    let (measured, shown) = measured_and_shown(&ctx, "Text.\n\n```py\n```", scroll);
    let (_, one_line) = measured_and_shown(&ctx, "Text.\n\n```py\nx\n```", scroll);
    assert_eq!(measured, shown, "scroll {scroll}");
    assert_eq!(shown, one_line, "scroll {scroll}");
  }
}

/// An empty code block outside the view takes the height of its last render, which is the height of a code block
/// with one line.
#[test]
fn a_culled_empty_code_block_keeps_its_height() {
  let mut all = Vec::new();
  for code in ["```py\n```", "```py\nx\n```"] {
    let md = format!("{}{code}\n\nOutro.", "Intro.\n\n".repeat(40));
    let ctx = Context::default();
    let mut heights = Vec::new();
    for _ in 0..3 {
      frame(&ctx, vec2(300.0, 100.0), |ui| {
        let top = ui.min_rect().top();
        MarkdownLabel::new(Id::NULL.with("culled"), &md).scroll_code_blocks(true).show(ui);
        heights.push(ui.min_rect().bottom() - top);
      });
    }
    assert!(heights.windows(2).all(|w| w[0] == w[1]), "{code:?}: {heights:?}");
    all.push(heights[0]);
  }
  assert_eq!(all[0], all[1]);
}

/// The size that `show` gives the label of `md` with the id `id` on a 600 by 400 screen, and the size that
/// `calculate_size` measures there, on each of three frames.
fn sizes_by_frame(ctx: &Context, id: Id, md: &str, hug_content: bool) -> Vec<(Vec2, Vec2)> {
  let mut frames = Vec::new();
  for _ in 0..3 {
    let (mut shown, mut measured) = (Vec2::ZERO, Vec2::ZERO);
    frame(ctx, vec2(600.0, 400.0), |ui| {
      let label = MarkdownLabel::new(id, md).hug_content(hug_content);
      measured = label.calculate_size(ui);
      shown = label.show(ui).response.rect.size();
    });
    frames.push((shown, measured));
  }
  frames
}

/// `calculate_size` measures the size that `show` gives a label that hugs its content, on each frame, also for a
/// table narrower than the available width. On a later frame, the measure culls a block whose size it knows, and
/// the block still counts at its own width, not at the available width.
///
/// `calculate_size` measures the width of the content also for a label that does not hug its content. That label
/// shows its text as wide as the available width, but a table at its own width.
#[test]
fn calculate_size_measures_the_width_of_a_narrow_table() {
  let ctx = Context::default();
  // Each text, and whether it has a paragraph.
  let texts =
    [("| a | b |\n|---|---|\n| 1 | 2 |", false), ("Intro.\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\nOutro.", true)];
  for (md, has_paragraph) in texts {
    let id = |hug_content: bool| Id::NULL.with(("narrow_table", md, hug_content));
    let hugging = sizes_by_frame(&ctx, id(true), md, true);
    assert!(hugging[0].0.x < 600.0, "{md:?}: {:?}", hugging[0]);
    let not_hugging = sizes_by_frame(&ctx, id(false), md, false);
    for (hug_content, frames) in [(true, &hugging), (false, &not_hugging)] {
      for (frame, ((shown, measured), (shown_hugging, _))) in frames.iter().zip(&hugging).enumerate() {
        let context = format!("{md:?}, hug_content {hug_content}, frame {frame}");
        assert_eq!(measured, shown_hugging, "{context}: measured, shown when it hugs its content");
        let expected = if hug_content || !has_paragraph { *shown_hugging } else { vec2(600.0, shown_hugging.y) };
        assert_eq!(*shown, expected, "{context}: shown");
      }
    }
  }
}

/// `show` sizes the text of a label that does not hug its content to the available width, and `calculate_size`
/// sizes it to the text. Each keeps its own size of the text, so a label that starts to hug its content, or stops,
/// under one id measures and shows as a label with a new id does. The blockquote puts the text on the segmented
/// path, which keeps the size of each range of text.
#[test]
fn a_label_that_starts_to_hug_its_content_measures_and_shows_the_width_of_its_text() {
  let md = "Fix it.\n\n> And then fix the next thing.";
  let ctx = Context::default();
  let fresh = sizes_by_frame(&ctx, Id::NULL.with("fresh"), md, true)[0].0;
  assert!(fresh.x < 600.0, "{fresh:?}");
  let id = Id::NULL.with("hug_key");
  for hug_content in [false, true, false] {
    for (frame, (shown, measured)) in sizes_by_frame(&ctx, id, md, hug_content).into_iter().enumerate() {
      let context = format!("hug_content {hug_content}, frame {frame}");
      assert_eq!(measured, fresh, "{context}: measured");
      let expected = if hug_content { fresh } else { vec2(600.0, fresh.y) };
      assert_eq!(shown, expected, "{context}: shown");
    }
  }
}

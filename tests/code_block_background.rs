//! The label allocates the background of each code block, so the background stays inside the response rect.

use std::sync::Arc;

use egui::{pos2, vec2, Color32, Context, Galley, Id, Pos2, RawInput, Rect, Shape, TextWrapMode, UiBuilder};
use egui_markdown::{MarkdownLabel, MarkdownStyle, OverflowWrap};
use pulldown_cmark::{Event, Options, Parser, Tag};

const CODE: &str = "```rust\nfn main() {}\n```";

/// The space that the label gets.
const MAX_RECT: Rect = Rect { min: pos2(20.0, 20.0), max: pos2(280.0, 380.0) };

/// What the label painted.
struct Shown {
  /// The response rect of the label.
  label: Rect,
  /// The rect of each code block background.
  backgrounds: Vec<Rect>,
  /// Each galley and the position where the label painted it.
  galleys: Vec<(Pos2, Arc<Galley>)>,
}

/// Add each shape in `shape` that is a rect with the fill `fill` or a text to `shown`.
fn collect(shape: &Shape, fill: Color32, shown: &mut Shown) {
  match shape {
    Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect(shape, fill, shown)),
    Shape::Rect(rect) if rect.fill == fill => shown.backgrounds.push(rect.rect),
    Shape::Text(text) => shown.galleys.push((text.pos, Arc::clone(&text.galley))),
    _ => {}
  }
}

/// Run two frames of the label that `label` makes from a new label, in [`MAX_RECT`].
fn show<'a>(md: &'a str, label: impl Fn(MarkdownLabel<'a>) -> MarkdownLabel<'a>) -> Shown {
  show_in(&Context::default(), md, label)
}

/// Run two frames of the label that `label` makes from a new label, in [`MAX_RECT`] of `ctx`.
fn show_in<'a>(ctx: &Context, md: &'a str, label: impl Fn(MarkdownLabel<'a>) -> MarkdownLabel<'a>) -> Shown {
  let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(300.0, 400.0));
  let mut result = None;
  for _ in 0..2 {
    let mut label_rect = Rect::NOTHING;
    let mut output = ctx.run_ui(RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
      let mut child = ui.new_child(UiBuilder::new().max_rect(MAX_RECT));
      label_rect = label(MarkdownLabel::new(Id::NULL.with("md"), md)).show(&mut child).response.rect;
    });
    let fill = ctx.global_style().visuals.code.bg_color;
    let mut shown = Shown { label: label_rect, backgrounds: Vec::new(), galleys: Vec::new() };
    for clipped in &output.shapes {
      collect(&clipped.shape, fill, &mut shown);
    }
    output.textures_delta.clear();
    result = Some(shown);
  }
  result.unwrap()
}

/// Return the response rect of the label and the rect of each code block background.
fn backgrounds(md: &str, scroll: bool, hug: bool) -> (Rect, Vec<Rect>) {
  let shown = show(md, |label| label.scroll_code_blocks(scroll).hug_content(hug));
  (shown.label, shown.backgrounds)
}

/// Return the position of the galley that has a row with `text`, and the rect of that row in the galley.
fn row_with(shown: &Shown, text: &str) -> (Pos2, Rect) {
  for (pos, galley) in &shown.galleys {
    for row in &galley.rows {
      if row.glyphs.iter().map(|g| g.chr).collect::<String>().contains(text) {
        return (*pos, row.rect());
      }
    }
  }
  panic!("no row with {text:?}");
}

/// A code block at the start or at the end of a label, of a blockquote or of a list item, in both render paths.
fn cases() -> [(&'static str, String); 5] {
  [
    ("a code block only", CODE.to_owned()),
    ("a code block at the end", format!("Text before.\n\n{CODE}")),
    ("a code block at the start", format!("{CODE}\n\nText after.")),
    ("a code block at the end of a blockquote", "> A quote.\n>\n> ```rust\n> fn main() {}\n> ```".to_owned()),
    ("a code block at the end of a list item", "- An item.\n\n  ```rust\n  fn main() {}\n  ```".to_owned()),
  ]
}

#[test]
fn the_background_of_a_code_block_is_inside_the_label() {
  for (name, md) in &cases() {
    for scroll in [false, true] {
      for hug in [false, true] {
        let (label, rects) = backgrounds(md, scroll, hug);
        assert_eq!(rects.len(), 1, "{name}, scroll {scroll}, hug {hug}");
        let bg = rects[0];
        assert!(label.contains_rect(bg), "{name}, scroll {scroll}, hug {hug}: label {label:?}, background {bg:?}");
      }
    }
  }
}

/// The padding at the edges of the label does not move a code block that has text above and below it. The label
/// starts at the top of the galley, and the background is the code row grown by the top and the bottom padding.
#[test]
fn a_code_block_between_paragraphs_keeps_its_place() {
  let shown = show(&format!("Text before.\n\n{CODE}\n\nText after."), |label| label);
  let [bg] = shown.backgrounds[..] else { panic!("{:?}", shown.backgrounds) };
  let (galley_pos, row) = row_with(&shown, "fn main");
  let padding = MarkdownStyle::default().code_block.padding;
  assert_eq!(galley_pos.y, shown.label.min.y);
  assert_eq!(bg.min.y - shown.label.min.y, row.min.y - padding[1]);
  assert_eq!(bg.max.y - shown.label.min.y, row.max.y + padding[3]);
}

/// A code line that wraps at any character fills the wrap width. The label that hugs its content stays inside the
/// available width.
#[test]
fn a_label_that_hugs_a_wrapped_code_block_stays_inside_the_available_width() {
  let md = format!("```\n{}\n```", "x".repeat(200));
  let shown = show(&md, |label| label.hug_content(true).overflow_wrap(OverflowWrap::BreakAll));
  assert!(shown.label.max.x <= MAX_RECT.max.x, "label {:?}", shown.label);
}

/// A label that does not wrap is wide enough for the right padding of a code line that is wider than the other
/// text.
#[test]
fn a_label_that_extends_has_the_right_padding_of_a_wide_code_block() {
  let md = format!("Text.\n\n```\n{}\n```", "x ".repeat(100));
  let shown = show(&md, |label| label.wrap_mode(TextWrapMode::Extend));
  let [bg] = shown.backgrounds[..] else { panic!("{:?}", shown.backgrounds) };
  let (galley_pos, row) = row_with(&shown, "x x");
  let padding = MarkdownStyle::default().code_block.padding;
  assert_eq!(bg.max.x - (galley_pos.x + row.max.x), padding[2], "background {bg:?}, row {row:?}");
}

/// An empty code block and the same block with one line, in each place a code block can be.
const EMPTY_AND_ONE_LINE: [(&str, &str); 7] = [
  ("```\n```", "```\nx\n```"),
  ("```rust\n```", "```rust\nx\n```"),
  ("```\n\n```", "```\nx\n```"),
  ("Text before.\n\n```\n```\n\nText after.", "Text before.\n\n```\nx\n```\n\nText after."),
  ("```\n```\n\n```\n```", "```\nx\n```\n\n```\nx\n```"),
  ("> A quote.\n>\n> ```\n> ```", "> A quote.\n>\n> ```\n> x\n> ```"),
  ("- An item.\n\n  ```\n  ```\n- Next.", "- An item.\n\n  ```\n  x\n  ```\n- Next."),
];

/// An empty code block shows as the box of a code block with one empty line, as GitHub shows it.
#[test]
fn an_empty_code_block_is_the_box_of_a_one_line_block() {
  for (empty, one_line) in EMPTY_AND_ONE_LINE {
    for scroll in [false, true] {
      let (empty_label, empty_rects) = backgrounds(empty, scroll, false);
      let (one_line_label, one_line_rects) = backgrounds(one_line, scroll, false);
      let heights = |rects: &[Rect]| rects.iter().map(|r| r.height()).collect::<Vec<_>>();
      assert_eq!(heights(&empty_rects), heights(&one_line_rects), "{empty:?}, scroll {scroll}");
      assert_eq!(
        empty_rects.iter().map(|r| r.min.y).collect::<Vec<_>>(),
        one_line_rects.iter().map(|r| r.min.y).collect::<Vec<_>>(),
        "{empty:?}, scroll {scroll}"
      );
      assert_eq!(empty_label, one_line_label, "{empty:?}, scroll {scroll}");
    }
  }
}

/// The buttons of an empty code block get its empty text, so a copy button copies nothing.
#[test]
fn the_buttons_of_an_empty_code_block_get_its_empty_text() {
  for scroll in [false, true] {
    let calls = std::cell::RefCell::new(Vec::new());
    let buttons =
      |_: &mut egui::Ui, code: &str, lang: &str| calls.borrow_mut().push((code.to_owned(), lang.to_owned()));
    show("```py\n```", |label| label.scroll_code_blocks(scroll).code_block_buttons(&buttons));
    assert_eq!(calls.into_inner().last(), Some(&(String::new(), "py".to_owned())), "scroll {scroll}");
  }
}

/// A streamed fence shows its box from the prefix that opens it, and the box keeps its height while the first
/// line arrives.
#[test]
fn a_streamed_fence_shows_its_box_from_the_opening_line() {
  let reply = "Intro\n\n```py\nprint(1)\n```\n";
  for scroll in [false, true] {
    let ctx = Context::default();
    let opened = reply.find("```").unwrap() + 3;
    let ends = reply.char_indices().map(|(at, _)| at).skip(1).chain([reply.len()]);
    let mut heights = Vec::new();
    for end in ends {
      let shown = show_in(&ctx, &reply[..end], |label| label.heal(true).scroll_code_blocks(scroll));
      if end >= opened {
        let [bg] = shown.backgrounds[..] else {
          panic!("{:?}: {:?}, scroll {scroll}", &reply[..end], shown.backgrounds)
        };
        heights.push((&reply[..end], bg.height()));
      }
    }
    // Heal shows a closing fence that is still a run of one or two backticks as a line of code.
    heights.retain(|(prefix, _)| !prefix.ends_with("\n`") && !prefix.ends_with("\n``"));
    let one_line = heights.last().unwrap().1;
    assert!(heights.iter().all(|(_, height)| *height == one_line), "scroll {scroll}: {heights:?}");
  }
}

/// A code block that goes back to empty, as when the closing fence of a streamed block completes, has the box of a
/// new empty block. The label lays out the empty block from the cache of the block with text. The box follows the
/// text when it comes back.
#[test]
fn a_code_block_that_goes_back_to_empty_has_the_box_of_a_new_empty_block() {
  let one_line = "A\n\n```py\nx\n```\n\nB";
  let empty = "A\n\n```py\n```\n\nB";
  for scroll in [false, true] {
    let ctx = Context::default();
    for md in [one_line, empty, one_line] {
      let shown = show_in(&ctx, md, |label| label.scroll_code_blocks(scroll));
      let fresh = show(md, |label| label.scroll_code_blocks(scroll));
      assert_eq!(shown.backgrounds, fresh.backgrounds, "{md:?}, scroll {scroll}");
      assert_eq!(shown.label, fresh.label, "{md:?}, scroll {scroll}");
    }
    let heights = |md| show(md, |label| label.scroll_code_blocks(scroll)).backgrounds[0].height();
    assert_eq!(heights(empty), heights(one_line), "scroll {scroll}");
  }
}

/// Replies with a fence in a list item: under a bullet, under an ordered marker, in a nested item, under a wide
/// marker, with tildes, with an indent other than the content indent of the item, indented with a tab, and on the
/// line of the list marker.
const LIST_ITEM_FENCES: [&str; 10] = [
  "Intro\n\n- Step:\n\n  ```bash\n  npm i\n  ```\n\nDone.",
  "Intro\n\n1. Step:\n   ```bash\n   npm i\n   ```\n\nDone.",
  "Intro\n\n- Outer:\n  - Inner:\n\n    ```bash\n    npm i\n    ```\n\nDone.",
  "Intro\n\n10. Step:\n\n    ```bash\n    npm i\n    ```\n\nDone.",
  "Intro\n\n- Step:\n\n  ~~~~py\n  x = 1\n  ~~~~\n\nDone.",
  "Intro\n\n- Step:\n\n ```bash\n npm i\n ```\n\nDone.",
  "Intro\n\n- Step:\n\n   ```bash\n   npm i\n   ```\n\nDone.",
  "Intro\n\n- Step:\n\n\t```bash\n\tnpm i\n\t```\n\nDone.",
  "Intro\n\n- ```bash\n  npm i\n  ```\n\nDone.",
  "Intro\n\n10. ```bash\n    npm i\n    ```\n\nDone.",
];

/// A streamed fence in a list item shows one box from the prefix that opens it, because the fence that heal
/// closes it with is in the list item too.
#[test]
fn a_streamed_fence_in_a_list_item_shows_one_box() {
  for reply in LIST_ITEM_FENCES {
    let opened = reply.find(['`', '~']).unwrap() + 3;
    for scroll in [false, true] {
      let ctx = Context::default();
      let ends = reply.char_indices().map(|(at, _)| at).skip(1).chain([reply.len()]);
      for end in ends {
        let prefix = &reply[..end];
        let shown = show_in(&ctx, prefix, |label| label.heal(true).scroll_code_blocks(scroll));
        let expected = usize::from(end >= opened);
        assert_eq!(shown.backgrounds.len(), expected, "{prefix:?}, scroll {scroll}: {:?}", shown.backgrounds);
      }
    }
  }
  // Heal does not close a fence in a quote, and the parser closes it at the end of the text.
  let reply = "Intro\n\n> - Step:\n>\n>   ```py\n>   x = 1\n>   ```\n\nDone.";
  for scroll in [false, true] {
    let ctx = Context::default();
    let ends = reply.char_indices().map(|(at, _)| at).skip(1).chain([reply.len()]);
    for end in ends {
      let shown = show_in(&ctx, &reply[..end], |label| label.heal(true).scroll_code_blocks(scroll));
      assert!(shown.backgrounds.len() <= 1, "{:?}, scroll {scroll}: {:?}", &reply[..end], shown.backgrounds);
    }
  }
}

/// A run of backticks in an indented code block is code, so heal closes no fence after it, the reply shows the one
/// box of the indented block, and heal leaves the complete reply as it is.
#[test]
fn a_run_of_backticks_in_an_indented_code_block_opens_no_fence() {
  let reply = "Example:\n\n    ```\n    code\n\nMore text.";
  for scroll in [false, true] {
    let ctx = Context::default();
    let ends = reply.char_indices().map(|(at, _)| at).skip(1).chain([reply.len()]);
    for end in ends {
      let shown = show_in(&ctx, &reply[..end], |label| label.heal(true).scroll_code_blocks(scroll));
      assert!(shown.backgrounds.len() <= 1, "{:?}, scroll {scroll}: {:?}", &reply[..end], shown.backgrounds);
    }
    assert_eq!(show(reply, |label| label.heal(true).scroll_code_blocks(scroll)).backgrounds.len(), 1);
  }
  assert!(matches!(egui_markdown::heal(reply), std::borrow::Cow::Borrowed(_)), "{:?}", egui_markdown::heal(reply));
}

/// Replies with a fence that ends with no closing fence, at a line indented less than its list item, and a reply
/// with a run indented 4 columns in a fence, which is code.
const FENCE_ENDS: [&str; 4] = [
  "- a\n  ```\n  x\nDone.\n\nMore.",
  "- a\n  ```\n  x\n- b\n  ```\n  y\n  ```\n\nDone.",
  "- a\n  ```\n  x\n\n```\nTop\n```\n\nEnd.",
  "```\nx\n    ```\ny\n```\n",
];

/// The number of code blocks that pulldown-cmark finds in `md`.
fn code_blocks(md: &str) -> usize {
  let options =
    Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES | Options::ENABLE_FOOTNOTES | Options::ENABLE_TASKLISTS;
  Parser::new_ext(md, options).filter(|event| matches!(event, Event::Start(Tag::CodeBlock(_)))).count()
}

/// A streamed reply shows a box for each code block of the prefix, and no box for a closing fence that heal adds
/// after a fence has ended.
#[test]
fn a_streamed_fence_that_ends_shows_no_second_box() {
  for reply in FENCE_ENDS {
    for scroll in [false, true] {
      let ctx = Context::default();
      let ends = reply.char_indices().map(|(at, _)| at).skip(1).chain([reply.len()]);
      for end in ends {
        let prefix = &reply[..end];
        let shown = show_in(&ctx, prefix, |label| label.heal(true).scroll_code_blocks(scroll));
        assert_eq!(
          shown.backgrounds.len(),
          code_blocks(prefix),
          "{prefix:?}, scroll {scroll}: {:?}",
          shown.backgrounds
        );
      }
    }
  }
}

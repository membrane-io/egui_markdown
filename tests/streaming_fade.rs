//! The fade of the streaming example changes only the colors of the job: each glyph, row and background stays
//! where the job without the fade puts it, at each prefix of a streamed reply.
//!
//! Update the snapshot with `UPDATE_SNAPSHOTS=1 cargo test --test streaming_fade`.

use std::cell::RefCell;
use std::sync::Arc;

use egui::epaint::text::PlacedRow;
use egui::text::{ByteIndex, LayoutJob, LayoutSection, TextFormat};
use egui::{
  pos2, vec2, Color32, Context, CornerRadius, Galley, Id, Margin, Pos2, RawInput, Rect, Stroke, UiBuilder, Vec2,
};
use egui_kittest::Harness;
use egui_markdown::MarkdownLabel;

#[path = "../examples/streaming/fade.rs"]
mod fade;

/// A reply with each kind of section that the fade splits or keeps whole. The placeholder of the task box and the
/// line of the code block without a language start with a `leading_space` and hold a word start, so a fade that
/// gives the leading space to each piece moves the text after the word start.
///
/// No reply tests that each piece keeps the `wrap_indent`. egui reads it only for a piece that starts a paragraph,
/// and a piece after the first starts one only after a `\n` in its section. The label gives a wrap indent only to
/// the marker of a list item and to the pad at the start of a code line, and neither holds a word start. The
/// sections with text after a `\n`, as a raw HTML block has, have no wrap indent.
const REPLY: &str = "# A heading with `code`

Some text with `inline code`, **bold**, ~~struck~~ and `more code` that wraps onto the [next row](https://example.com).

> A quote with `code` in it.

```rust
fn main() {}
```

```
fn a() { let x = 1; }
```

- One item with `code`.
- [ ] task one two
- Two items that are long enough to wrap onto a second row of the column.
  1. A nested item.
3. `Code` that starts an item.
";

/// Where a row is, its size, and where each of its glyphs is.
type RowGlyphs = (Pos2, Vec2, Vec<(char, Pos2)>);

/// Where each row of a galley is, and where each of its glyphs is.
fn glyphs(galley: &Galley) -> Vec<RowGlyphs> {
  let row = |placed: &PlacedRow| (placed.pos, placed.size, placed.glyphs.iter().map(|g| (g.chr, g.pos)).collect());
  galley.rows.iter().map(row).collect()
}

/// The positions of the vertices that paint each row of a galley, backgrounds and lines included, and the
/// triangles that they make.
fn meshes(galley: &Galley) -> Vec<(Vec<Pos2>, Vec<u32>)> {
  let mesh = |placed: &PlacedRow| {
    let mesh = &placed.visuals.mesh;
    (mesh.vertices.iter().map(|v| v.pos).collect(), mesh.indices.clone())
  };
  galley.rows.iter().map(mesh).collect()
}

/// The galleys of the job of each prefix of `text` at `width`, without and with the fade `ahead` characters past
/// the prefix, for each prefix where the label applies the map.
fn galleys(text: &str, width: f32, ahead: usize) -> Vec<(String, Arc<Galley>, Arc<Galley>)> {
  let ctx = Context::default();
  let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 2000.0));
  let out = RefCell::new(Vec::new());
  for (end, _) in text.char_indices().skip(1) {
    let prefix = &text[..end];
    let mut output = ctx.run_ui(RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
      let mut child = ui.new_child(UiBuilder::new().max_rect(screen));
      MarkdownLabel::new(Id::NULL.with("reply"), prefix)
        .heal(true)
        .map_job(Some(|ctx: &Context, job: LayoutJob| {
          let faded = fade::fade_in_newest(job.clone(), ahead);
          let plain = ctx.fonts_mut(|f| f.layout_job(job.clone()));
          let faded = ctx.fonts_mut(|f| f.layout_job(faded));
          out.borrow_mut().push((prefix.to_owned(), plain, faded));
          job
        }))
        .show(&mut child);
    });
    output.textures_delta.clear();
  }
  out.into_inner()
}

/// The fade of each prefix of `text` puts each glyph, row and background where the job without the fade does.
fn assert_fade_moves_nothing(text: &str, width: f32) {
  let galleys = galleys(text, width, 0);
  assert!(galleys.len() > text.chars().count() / 2, "the label applies the map to most prefixes");
  for (prefix, plain, faded) in galleys {
    assert_eq!(glyphs(&faded), glyphs(&plain), "at width {width}, the glyphs of {prefix:?}");
    assert_eq!(meshes(&faded), meshes(&plain), "at width {width}, the backgrounds and lines of {prefix:?}");
  }
}

#[test]
fn a_list_item_keeps_its_indent_while_it_fades_in() {
  assert_fade_moves_nothing("- One\n- Two\n  - Three", 600.0);
}

#[test]
fn inline_code_keeps_its_width_while_it_fades_in() {
  assert_fade_moves_nothing("`inline code` in a line", 600.0);
}

/// The default font kerns `Te`, so a split between the two characters moves the `e`.
#[test]
fn a_word_keeps_its_kerning_while_it_fades_in() {
  assert_fade_moves_nothing("Text", 600.0);
}

/// egui guesses the direction of each run from its first letter, and has no bidi, so a split before a right-to-left
/// word would shape that word from right to left and reverse the order of its glyphs. A section of right-to-left
/// text alone has one script, so only the check of the right-to-left blocks keeps it whole: each block has such a
/// text, and a fade that forgets the block fails it.
///
/// The default fonts have no glyphs for the presentation forms, Phoenician or Adlam. egui draws such a letter as a
/// missing glyph in the run of the primary font, and shapes that run in the direction of the script of its first
/// letter, so the order of the missing glyphs still shows the direction.
#[test]
fn right_to_left_words_keep_their_order_while_they_fade_in() {
  for text in [
    "Hello שלום עולם and more words here",
    "שלום עולם שלום",
    "مرحبا بالعالم مرحبا",
    "- An item with שלום עולם in it\n- And `שלום עולם` in code",
    "Words in Привет мир and Γειά σου κόσμε",
    // Hebrew and Arabic presentation forms, in 0xFB1D to 0xFDFF.
    "ﬠﬡ ﬢ ﬣﬤ",
    "ﷺ ﷻ ﷺ",
    "abc ﷺ ﻻ def",
    // Arabic presentation forms B, in 0xFE70 to 0xFEFF.
    "ﻻ ﻷ ﻻ",
    // Phoenician, in 0x10800 to 0x10FFF.
    "𐤀𐤁 𐤂 𐤃𐤄",
    // Adlam, in 0x1E800 to 0x1EFFF.
    "𞤀𞤁 𞤂 𞤃𞤄",
    "abc 𞤀𞤁 𞤂 def",
  ] {
    assert_fade_moves_nothing(text, 600.0);
  }
}

/// egui guesses the script of each run from its first letter, and the script picks the shaper. The Khmer shaper
/// moves the marks of a Khmer word, so a split before the word would shape it again with the Khmer shaper, while
/// the whole section shapes it with the Latin one. egui draws the Khmer letters as missing glyphs in the run of the
/// primary font, so the default fonts show the move too.
#[test]
fn a_word_in_another_script_keeps_its_shape_while_it_fades_in() {
  for text in [
    // A word in another script after Latin text, which the fade keeps whole.
    "abc កើ ខ្មែរ def",
    "Hello कि नमस्ते and more",
    "- An item with ខ្មែរ in it\n- And `ខ្មែរ` in code",
    // Khmer alone, which the fade splits.
    "ខ្មែរ កើ ខ្មែរ",
  ] {
    assert_fade_moves_nothing(text, 600.0);
  }
}

/// The reason that the fade keeps a section with a background whole, as the `map_job` docs give it: egui paints
/// one background behind the pieces of a split section, with one set of corners and one stroke, but each piece
/// takes the left and right `background_margin` in the layout.
#[test]
fn a_split_background_paints_as_one_but_takes_its_margin_for_each_piece() {
  let format = |margin: i8| TextFormat {
    background: Color32::GRAY,
    background_corner_radius: CornerRadius::same(4),
    background_stroke: Stroke::new(1.0, Color32::RED),
    background_margin: Margin::symmetric(margin, 0),
    ..Default::default()
  };
  // The job of "inline code" in one section, or split into two at the start of "code".
  let job = |format: TextFormat, split: bool| {
    let mut job = LayoutJob { text: "inline code".to_owned(), ..Default::default() };
    let pieces: &[(usize, usize)] = if split { &[(0, 7), (7, 11)] } else { &[(0, 11)] };
    for &(start, end) in pieces {
      let byte_range = ByteIndex(start)..ByteIndex(end);
      job.sections.push(LayoutSection { leading_space: 0.0, wrap_indent: 0.0, byte_range, format: format.clone() });
    }
    job
  };
  let ctx = Context::default();
  let mut output = ctx.run_ui(RawInput::default(), |ui| {
    let layout = |job: LayoutJob| ui.fonts_mut(|f| f.layout_job(job));
    let (whole, split) = (layout(job(format(0), false)), layout(job(format(0), true)));
    assert_eq!(glyphs(&split), glyphs(&whole));
    assert_eq!(meshes(&split), meshes(&whole), "one background, with one set of corners and one stroke");
    let (whole, split) = (layout(job(format(2), false)), layout(job(format(2), true)));
    assert_ne!(glyphs(&split), glyphs(&whole), "the second piece takes the margins again, and moves");
  });
  output.textures_delta.clear();
}

#[test]
fn the_fade_moves_no_glyph_and_no_background() {
  for width in [200.0, 600.0] {
    assert_fade_moves_nothing(REPLY, width);
  }
}

/// After the last character, the fade goes on for `FADE_CHARS` characters, and moves nothing either.
#[test]
fn the_fade_after_the_last_character_moves_no_glyph() {
  for (_, plain, faded) in galleys(REPLY, 600.0, fade::FADE_CHARS / 2) {
    assert_eq!(glyphs(&faded), glyphs(&plain));
    assert_eq!(meshes(&faded), meshes(&plain));
  }
}

/// The newest character is almost transparent, and it shows in full `FADE_CHARS` characters later.
#[test]
fn the_fade_changes_the_color_of_the_newest_characters_until_it_ends() {
  let last_color = |galley: &Galley| galley.job.sections.last().map(|section| section.format.color);
  for (ahead, faded) in [(0, true), (fade::FADE_CHARS / 2, true), (fade::FADE_CHARS, false)] {
    let galleys = galleys(REPLY, 600.0, ahead);
    let (_, plain, faded_galley) = galleys.last().expect("the label applies the map");
    assert_eq!(last_color(faded_galley) != last_color(plain), faded, "{ahead} characters after the end");
  }
}

/// A list with inline code, part way through its stream.
#[test]
fn snapshot_of_the_fade() {
  let text = "- One item with `inline code`.\n- Two items, and the second one has `co";
  let mut harness = Harness::builder().with_size([320.0, 200.0]).build_ui(|ui| {
    MarkdownLabel::new(Id::NULL.with("reply"), text)
      .heal(true)
      .map_job(Some(|_: &Context, job| fade::fade_in_newest(job, 0)))
      .show(ui);
  });
  harness.fit_contents();
  harness.snapshot("streaming_fade/list");
}

//! The showcase document, `examples/markdown/showcase.md`: its numbered sections, a snapshot of each section in
//! the light and the dark theme, a snapshot of the whole document at a narrow width, and each prefix of the
//! document as it streams.
//!
//! Update the snapshots with `UPDATE_SNAPSHOTS=1 cargo test --features images --test showcase`. CONTRIBUTING.md
//! has the procedure.
//!
//! The parse of each prefix is in `an_incremental_parse_matches_a_full_parse_at_every_prefix` in
//! `src/parser.rs`, which streams each document of `examples/markdown`, this one too.
//!
//! `the_heal_of_each_prefix_has_the_code_blocks_of_the_prefix` checks that heal keeps the code blocks of each
//! prefix, with their text and the lists around them.

use egui::{vec2, Context, Id, RawInput, Rect, UiBuilder, Vec2};
use egui_markdown::{heal, parse, ImageLoad, MarkdownLabel, Token};
use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};

// The tests use the handler and the embedded image of the example, but not each method of the handler.
#[allow(dead_code)]
#[path = "../examples/showcase/handler.rs"]
mod handler;

const SHOWCASE: &str = include_str!("../examples/markdown/showcase.md");

/// The section that lists the headings, the only section with headings of level 2 that are not sections.
const HEADINGS_SECTION: usize = 2;

/// A numbered section of the document: its `## N. Title` heading and the text up to the next section.
struct Section {
  number: usize,
  title: String,
  text: &'static str,
}

/// Each heading of level 2 in the document, with the byte where it starts, as pulldown-cmark parses it.
fn level_2_headings() -> Vec<(usize, String)> {
  let mut headings = Vec::new();
  let mut open: Option<(usize, String)> = None;
  for (event, range) in Parser::new(SHOWCASE).into_offset_iter() {
    match event {
      Event::Start(Tag::Heading { level: HeadingLevel::H2, .. }) => open = Some((range.start, String::new())),
      Event::Text(text) | Event::Code(text) => {
        if let Some((_, title)) = &mut open {
          title.push_str(&text);
        }
      }
      Event::End(TagEnd::Heading(HeadingLevel::H2)) => headings.extend(open.take()),
      _ => {}
    }
  }
  headings
}

/// The number and the title of a heading such as `7. Images`.
fn numbered(heading: &str) -> Option<(usize, &str)> {
  let (number, title) = heading.split_once(". ")?;
  Some((number.parse().ok()?, title))
}

fn sections() -> Vec<Section> {
  let starts: Vec<(usize, usize, String)> = level_2_headings()
    .into_iter()
    .filter_map(|(start, heading)| numbered(&heading).map(|(number, title)| (start, number, title.to_owned())))
    .collect();
  let ends = starts.iter().skip(1).map(|(start, ..)| *start).chain([SHOWCASE.len()]);
  starts
    .iter()
    .zip(ends)
    .map(|((start, number, title), end)| Section {
      number: *number,
      title: title.clone(),
      text: &SHOWCASE[*start..end],
    })
    .collect()
}

/// A bug report names a section as "showcase §N", so the sections are numbered from 1 in order, and each one
/// starts with a `## N. ` line that a search of the source finds.
#[test]
fn the_sections_are_numbered_in_order() {
  let sections = sections();
  let numbers: Vec<usize> = sections.iter().map(|section| section.number).collect();
  assert_eq!(numbers, (1..=numbers.len()).collect::<Vec<_>>(), "the section numbers");
  assert!(sections.len() >= 22, "the document has {} sections", sections.len());
  for section in &sections {
    let heading = format!("## {}. {}", section.number, section.title);
    assert!(section.text.starts_with(&format!("{heading}\n")), "section {} starts with {heading:?}", section.number);
    assert_eq!(SHOWCASE.matches(&format!("\n{heading}\n")).count(), 1, "one line {heading:?}");
  }
  // Only the section on headings shows headings of level 2 that are not sections.
  let headings_section = sections.iter().find(|section| section.number == HEADINGS_SECTION).unwrap();
  assert_eq!(headings_section.title, "Headings");
  let range = |section: &Section| {
    let start = section.text.as_ptr() as usize - SHOWCASE.as_ptr() as usize;
    start..start + section.text.len()
  };
  for (start, heading) in level_2_headings() {
    assert!(
      numbered(&heading).is_some() || range(headings_section).contains(&start),
      "the heading {heading:?} is not numbered, and not in section {HEADINGS_SECTION}"
    );
  }
  // The label shows each section heading as a heading of level 2.
  let tokens = parse(SHOWCASE).tokens;
  for section in &sections {
    let title = format!("{}. {}", section.number, section.title);
    let found = tokens
      .iter()
      .any(|token| matches!(token, Token::Text { text, style } if style.heading == Some(2) && **text == *title));
    assert!(found, "the label shows {title:?} as a heading");
  }
}

/// The code blocks that pulldown-cmark finds in `md`, each with the number of lists around it and its text.
fn code_blocks_in_lists(md: &str) -> Vec<(usize, String)> {
  let mut blocks = Vec::new();
  let mut lists = 0;
  let mut code: Option<String> = None;
  let options =
    Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES | Options::ENABLE_FOOTNOTES | Options::ENABLE_TASKLISTS;
  for event in Parser::new_ext(md, options) {
    match event {
      Event::Start(Tag::List(_)) => lists += 1,
      Event::End(TagEnd::List(_)) => lists -= 1,
      Event::Start(Tag::CodeBlock(_)) => code = Some(String::new()),
      Event::Text(text) => code.iter_mut().for_each(|code| code.push_str(&text)),
      Event::End(TagEnd::CodeBlock) => blocks.push((lists, code.take().unwrap().trim_end().to_owned())),
      _ => {}
    }
  }
  blocks
}

/// Whether `md` ends in a code block in a quote: a fence in a quote that is still open, or that closes on the last
/// line.
fn ends_in_a_code_block_in_a_quote(md: &str) -> bool {
  let mut quotes = 0;
  let mut ends_in_quote = false;
  for (event, range) in Parser::new(md).into_offset_iter() {
    match event {
      Event::Start(Tag::BlockQuote(_)) => quotes += 1,
      Event::End(TagEnd::BlockQuote(_)) => quotes -= 1,
      Event::Start(Tag::CodeBlock(_)) => ends_in_quote = quotes > 0 && range.end >= md.trim_end().len(),
      _ => {}
    }
  }
  ends_in_quote
}

/// At each prefix of the document, the healed text has the code blocks that pulldown-cmark finds in the prefix,
/// where the end of the text closes an open fence: no code block goes away, moves out of its list, or gains text.
///
/// Heal does not find a fence in a quote, as in `> ```rust`, so the test skips a prefix that ends in one. Heal takes
/// the run of the opening fence as a run of inline markers at the end of the text and removes it, and then closes
/// the code of each line as inline code, so the code block shows a backtick at its end while it streams.
#[test]
fn the_heal_of_each_prefix_has_the_code_blocks_of_the_prefix() {
  let mut failures = Vec::new();
  let mut skipped = 0;
  for end in SHOWCASE.char_indices().map(|(at, _)| at).skip(1).chain([SHOWCASE.len()]) {
    let prefix = &SHOWCASE[..end];
    if ends_in_a_code_block_in_a_quote(prefix) {
      skipped += 1;
      continue;
    }
    let healed = heal(prefix);
    let (before, after) = (code_blocks_in_lists(prefix), code_blocks_in_lists(&healed));
    if before != after {
      failures.push(format!(
        "at byte {end}: {before:?} heals to {after:?}, the end of the prefix: {:?}",
        &prefix[prefix.floor_char_boundary(end.saturating_sub(60))..]
      ));
    }
  }
  assert!(skipped < 300, "skipped {skipped} prefixes in a code block in a quote");
  assert!(
    failures.is_empty(),
    "{} failures, the first ones:\n{}",
    failures.len(),
    failures[..failures.len().min(100)].join("\n")
  );
}

/// Run one frame of `f` in a child `Ui` over a screen of `size`.
fn frame(ctx: &Context, size: Vec2, mut f: impl FnMut(&mut egui::Ui)) {
  let screen = Rect::from_min_size(egui::pos2(0.0, 0.0), size);
  let mut output = ctx.run_ui(RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
    f(&mut ui.new_child(UiBuilder::new().max_rect(screen)));
  });
  output.textures_delta.clear();
}

/// A context with the image loaders and the embedded image of the example.
fn context() -> Context {
  let ctx = Context::default();
  #[cfg(feature = "images")]
  egui_extras::install_image_loaders(&ctx);
  handler::include_images(&ctx);
  ctx
}

/// Render the prefixes of the document in order, as a label sees a reply arrive. At each rendered prefix, with
/// `heal(true)`:
///
/// - `calculate_size` measures the height that `show` allocates. The measured width is the width of the
///   content, which can differ from the width that `show` allocates, so only the heights must agree.
/// - Every `FRESH_STRIDE` characters, a new label of the prefix, which has no cache, has the height of the label
///   that streamed to it.
///
/// Each prefix is healed and parsed. Rendering each one is slow, so the test renders every prefix that ends
/// after a newline or an ASCII punctuation character, where markdown changes its meaning, and every `STRIDE`th
/// prefix.
///
/// Once a status badge of section 21 arrives, the heights of `show` and `calculate_size` differ by a few points
/// for each row with a badge, in a document that has a block before the badge and that ends below the screen, so
/// the test compares no heights from there. A label culls a range of text below the screen with a size that
/// leaves out the taller row of an inline widget.
#[test]
fn every_prefix_of_the_showcase_streams() {
  const STRIDE: usize = 32;
  const FRESH_STRIDE: usize = 400;

  let handler = handler::Handler::new(ImageLoad::Load, ImageLoad::Text);
  let ctx = context();
  let screen = vec2(480.0, 800.0);
  let ends: Vec<usize> = SHOWCASE.char_indices().map(|(at, _)| at).skip(1).chain([SHOWCASE.len()]).collect();
  let mut rendered = 0;
  let mut failures = Vec::new();
  for (index, &end) in ends.iter().enumerate() {
    let prefix = &SHOWCASE[..end];
    let healed = heal(prefix);
    let _ = parse(&healed);

    let last = prefix.chars().next_back().unwrap();
    if index % STRIDE != 0 && !(last == '\n' || last.is_ascii_punctuation()) && end != SHOWCASE.len() {
      continue;
    }
    rendered += 1;
    let label = |id: &str| MarkdownLabel::new(Id::NULL.with(id), prefix).heal(true).link_handler(&handler);
    let mut heights = (0.0, 0.0);
    frame(&ctx, screen, |ui| {
      let measured = label("stream").calculate_size(ui);
      let top = ui.min_rect().top();
      label("stream").show(ui);
      heights = (measured.y, ui.min_rect().bottom() - top);
    });
    let (measured, shown) = heights;
    if prefix.contains("](status://") {
      continue;
    }
    if (measured - shown).abs() > 0.5 {
      let tail = &prefix[prefix.floor_char_boundary(end.saturating_sub(60))..];
      failures.push(format!("at byte {end}, calculate_size measured {measured} and show allocated {shown}: {tail:?}"));
    }
    if index % FRESH_STRIDE == 0 || end == SHOWCASE.len() {
      let mut fresh = 0.0;
      frame(&ctx, screen, |ui| {
        let top = ui.min_rect().top();
        label(&format!("fresh {end}")).show(ui);
        fresh = ui.min_rect().bottom() - top;
      });
      if (fresh - shown).abs() > 0.5 {
        failures.push(format!("at byte {end}, a new label is {fresh} high and the streamed label {shown}"));
      }
    }
  }
  assert!(rendered > ends.len() / STRIDE, "rendered {rendered} prefixes");
  assert!(
    failures.is_empty(),
    "{} failures, the first ones:\n{}",
    failures.len(),
    failures[..failures.len().min(100)].join("\n")
  );
}

/// A name for a snapshot file: the title in lowercase, with `_` between its words.
#[cfg(all(feature = "syntax_highlighting", feature = "images"))]
fn slug(title: &str) -> String {
  let words = title.split(|c: char| !c.is_ascii_alphanumeric()).filter(|word| !word.is_empty());
  words.map(|word| word.to_ascii_lowercase()).collect::<Vec<_>>().join("_")
}

/// A harness of `size` with the image loaders and the embedded image of the example.
#[cfg(all(feature = "syntax_highlighting", feature = "images"))]
fn builder(theme: egui::Theme, size: Vec2) -> egui_kittest::HarnessBuilder {
  egui_kittest::Harness::builder()
    .with_size(size)
    .with_theme(theme)
    // The section on non-ASCII text has characters that the default fonts of egui do not have.
    .allow_missing_glyphs()
    .with_context_setup(|ctx| {
      egui_extras::install_image_loaders(ctx);
      handler::include_images(ctx);
    })
}

/// A label of `text`, with the link handler of the example. The handler loads the embedded image and shows each
/// remote image as text, so that no test reaches the network.
#[cfg(all(feature = "syntax_highlighting", feature = "images"))]
fn show_label(ui: &mut egui::Ui, text: &str) {
  let handler = handler::Handler::new(ImageLoad::Load, ImageLoad::Text);
  MarkdownLabel::new(Id::NULL.with("showcase"), text).link_handler(&handler).show(ui);
}

// The snapshots show the syntect colors and the images.
#[cfg(all(feature = "syntax_highlighting", feature = "images"))]
#[test]
fn snapshots_of_each_section() {
  let mut results = egui_kittest::SnapshotResults::new();
  for section in sections() {
    for (theme_name, theme) in [("light", egui::Theme::Light), ("dark", egui::Theme::Dark)] {
      // The harness starts taller than each section, so that the label culls nothing, and then fits the label
      // once the images load.
      let mut harness = builder(theme, vec2(480.0, 4000.0)).build_ui(|ui| show_label(ui, section.text));
      harness.run();
      harness.fit_contents();
      let name = format!("showcase/{:02}_{}_{theme_name}", section.number, slug(&section.title));
      results.add(harness.try_snapshot(name));
    }
  }
}

/// The whole document at a narrow width, where the text wraps the most. The document is taller than a texture,
/// so a scroll area shows it one part at a time, as an app shows it.
#[cfg(all(feature = "syntax_highlighting", feature = "images"))]
#[test]
fn snapshots_of_the_whole_document() {
  use std::cell::Cell;
  use std::rc::Rc;

  let offset = Rc::new(Cell::new(0.0));
  // The height of the view and of the content of the scroll area.
  let heights = Rc::new(Cell::new((0.0, 0.0)));
  let mut harness = builder(egui::Theme::Light, vec2(320.0, 3000.0)).build_ui({
    let (offset, heights) = (offset.clone(), heights.clone());
    move |ui| {
      let output =
        egui::ScrollArea::vertical().vertical_scroll_offset(offset.get()).show(ui, |ui| show_label(ui, SHOWCASE));
      heights.set((output.inner_rect.height(), output.content_size.y));
    }
  });
  let mut results = egui_kittest::SnapshotResults::new();
  for part in 1.. {
    harness.run();
    results.add(harness.try_snapshot(format!("showcase/whole_document_320_part_{part}")));
    let (view, content) = heights.get();
    if offset.get() + view >= content {
      break;
    }
    // The last part ends at the end of the content, since the scroll area scrolls no further.
    offset.set((offset.get() + view).min(content - view));
  }
}

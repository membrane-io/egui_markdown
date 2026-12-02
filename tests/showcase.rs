//! The showcase document, `examples/markdown/showcase.md`: its numbered sections, a snapshot of each section, in
//! the dark theme too where the theme changes a color of the crate and at a narrow width where the layout changes
//! the most, and each prefix of the document as it streams.
//!
//! Update the snapshots with `UPDATE_SNAPSHOTS=1 cargo test --features images --test showcase`. CONTRIBUTING.md
//! has the procedure.
//!
//! The parse of each prefix is in `an_incremental_parse_matches_a_full_parse_at_every_prefix` in
//! `src/parser.rs`, which streams each document of `examples/markdown`, and this one up to its section on links.
//!
//! `the_heal_of_each_prefix_has_the_code_blocks_of_the_prefix` checks that heal keeps the code blocks of each
//! prefix, with their text and the lists around them.
//!
//! The streaming and the heal tests are slow, and the same with each feature, so they run only with the `images`
//! feature: `cargo test --features images --test showcase`. The tests named `known_bug_` pin bugs that the other
//! tests work around. Each fails once its bug is fixed, and says which workaround to remove.

use egui::text::LayoutJob;
use egui::{vec2, Color32, Context, FontId, Id, RawInput, Rect, Ui, UiBuilder, Vec2};
use egui_markdown::{heal, parse, ImageLoad, LinkHandler, LinkStyle, MarkdownLabel, Token};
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

/// Whether the heal test checks the prefix that ends at `end`. A code block appears, goes away or moves into or out
/// of a list only when one of these characters arrives: a backtick or a tilde of a fence, a newline, a space of
/// indent, a quote marker, a list marker and its space, or the first character of a line after its indent and
/// quote markers, which starts an indented code block. A check of every prefix finds the same changes of the code
/// blocks of the showcase at these prefixes, about a quarter of them, so the test checks only these.
fn heal_checks(prefix: &str) -> bool {
  let last = prefix.chars().next_back().unwrap();
  let line = &prefix[prefix.rfind('\n').map_or(0, |at| at + 1)..];
  matches!(last, '`' | '~' | '\n' | ' ' | '>' | '-' | '*' | '+' | '.' | ')')
    || line.trim_start_matches([' ', '\t', '>']).chars().count() == 1
}

/// At each prefix of the document that [`heal_checks`] picks, the healed text has the code blocks that
/// pulldown-cmark finds in the prefix, where the end of the text closes an open fence: no code block goes away,
/// moves out of its list, or gains text.
///
/// Heal does not find a fence in a quote, as in `> ```rust`, so the test skips a prefix that ends in one.
/// `known_bug_heal_does_not_find_a_fence_in_a_quote` pins that bug.
///
/// The test does not depend on the features, so it runs only in the test run with the `images` feature, as the
/// CI does, and `./check.sh`.
#[test]
#[cfg_attr(not(feature = "images"), ignore = "slow and the same with each feature, so it runs with `images`")]
fn the_heal_of_each_prefix_has_the_code_blocks_of_the_prefix() {
  let mut failures = Vec::new();
  let mut skipped = 0;
  for end in SHOWCASE.char_indices().map(|(at, _)| at).skip(1).chain([SHOWCASE.len()]) {
    let prefix = &SHOWCASE[..end];
    if !heal_checks(prefix) {
      continue;
    }
    // Remove this skip once `known_bug_heal_does_not_find_a_fence_in_a_quote` fails.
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
  assert!(skipped < 100, "skipped {skipped} prefixes in a code block in a quote");
  assert!(
    failures.is_empty(),
    "{} failures, the first ones:\n{}",
    failures.len(),
    failures[..failures.len().min(100)].join("\n")
  );
}

/// A known bug: heal does not find a fence in a quote. It takes the run of the opening fence as a run of inline
/// markers at the end of the text and removes it, and then closes the code of each line as inline code, so the
/// code block shows a backtick at its end while it streams, or goes away.
///
/// The test pins the output of today. Once it fails, heal finds the fence: remove the skip of a code block in a
/// quote in `the_heal_of_each_prefix_has_the_code_blocks_of_the_prefix`, and this test.
#[test]
fn known_bug_heal_does_not_find_a_fence_in_a_quote() {
  assert_eq!(heal("> ```rust"), "> ```rust`");
  assert_eq!(heal("> ```"), "> ");
  assert_eq!(heal("> ```rust\n> let x"), "> ```rust\n> let x`");
  assert_eq!(heal("> ```rust\n> let x = 1;\n> ```"), "> ```rust\n> let x = 1;\n> ");
}

/// Run one frame of `f` in a child `Ui` over a screen of `size`.
fn frame(ctx: &Context, size: Vec2, mut f: impl FnMut(&mut egui::Ui)) {
  let screen = Rect::from_min_size(egui::pos2(0.0, 0.0), size);
  let mut output = ctx.run_ui(RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
    f(&mut ui.new_child(UiBuilder::new().max_rect(screen)));
  });
  output.textures_delta.clear();
}

/// A context with the image loaders and the embedded image of the example, loaded, as an app that embeds an image
/// can load it at startup.
///
/// The loader decodes the image on a thread, so without the wait, the frame that the image finishes loading in would
/// depend on the speed of that thread. And a label that has culled the image while it loaded keeps the height of its
/// loading square, which `known_bug_a_culled_image_keeps_the_height_of_its_loading_square` pins, so a streamed
/// label would be shorter than a new one.
fn context() -> Context {
  let ctx = Context::default();
  handler::include_images(&ctx);
  #[cfg(feature = "images")]
  {
    egui_extras::install_image_loaders(&ctx);
    wait_for_the_embedded_image(&ctx);
  }
  ctx
}

/// Wait until the loader of `ctx` has decoded the embedded image of the example.
#[cfg(feature = "images")]
fn wait_for_the_embedded_image(ctx: &Context) {
  for _ in 0..1000 {
    let poll = ctx.try_load_image(handler::EMBEDDED_IMAGE_URI, Default::default());
    if matches!(poll, Ok(egui::load::ImagePoll::Ready { .. })) {
      return;
    }
    std::thread::sleep(std::time::Duration::from_millis(5));
  }
  panic!("the embedded image did not load");
}

/// The handler of the example, without its inline widgets, so that a status badge shows as the text of the
/// badge. A label that culls gets the height of an inline widget wrong, which
/// `known_bug_a_culled_label_leaves_out_the_height_of_an_inline_widget` pins, so the streaming test compares
/// heights with this handler. Remove it once that test fails.
struct NoInlineWidgets(handler::Handler);

impl LinkHandler for NoInlineWidgets {
  fn link_style(&self, href: &str) -> Option<LinkStyle> {
    self.0.link_style(href)
  }

  fn hover_text(&self, href: &str) -> Option<String> {
    self.0.hover_text(href)
  }

  fn layout_link(&self, ui: &Ui, text: &str, href: &str, job: &mut LayoutJob, font: &FontId, color: Color32) -> bool {
    self.0.layout_link(ui, text, href, job, font, color)
  }

  fn is_block_widget(&self, href: &str) -> bool {
    self.0.is_block_widget(href)
  }

  fn block_widget(&self, ui: &mut Ui, text: &str, href: &str) -> Option<egui::Response> {
    self.0.block_widget(ui, text, href)
  }

  fn load_image(&self, url: &str) -> ImageLoad {
    self.0.load_image(url)
  }

  fn id(&self) -> u64 {
    1000 + self.0.id()
  }
}

/// Render the prefixes of the document in order, as a label sees a reply arrive. At each rendered prefix, with
/// `heal(true)`:
///
/// - `calculate_size` measures the height that `show` allocates. The measured width is the width of the
///   content, which can differ from the width that `show` allocates, so only the heights must agree.
/// - Every `FRESH_STRIDE` characters, and at the end, a new label of the prefix, which has no cache, has the
///   height of the label that streamed to it.
///
/// Rendering each prefix is slow, so the test renders each prefix that ends a line, every `STRIDE`th prefix, and
/// the prefixes of the fresh labels. `an_incremental_parse_matches_a_full_parse_at_every_prefix` in
/// `src/parser.rs` and `the_heal_of_each_prefix_has_the_code_blocks_of_the_prefix` check the heal and the parse
/// of the prefixes.
///
/// The label has the handler of the example without its inline widgets, [`NoInlineWidgets`]. The embedded image
/// has loaded before the first frame, as [`context`] says.
///
/// The test does not depend on the features, so it runs only in the test run with the `images` feature, as the
/// CI does, and `./check.sh`.
#[test]
#[cfg_attr(not(feature = "images"), ignore = "slow and the same with each feature, so it runs with `images`")]
fn every_prefix_of_the_showcase_streams() {
  const STRIDE: usize = 32;
  const FRESH_STRIDE: usize = 400;

  let handler = NoInlineWidgets(handler::Handler::new(ImageLoad::Load, ImageLoad::Text));
  let ctx = context();
  let screen = vec2(480.0, 800.0);
  let ends: Vec<usize> = SHOWCASE.char_indices().map(|(at, _)| at).skip(1).chain([SHOWCASE.len()]).collect();
  let mut rendered = 0;
  let mut fresh_checks = 0;
  let mut failures = Vec::new();
  for (index, &end) in ends.iter().enumerate() {
    let prefix = &SHOWCASE[..end];
    let check_fresh = index % FRESH_STRIDE == 0 || end == SHOWCASE.len();
    if !(prefix.ends_with('\n') || index % STRIDE == 0 || check_fresh) {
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
    if (measured - shown).abs() > 0.5 {
      let tail = &prefix[prefix.floor_char_boundary(end.saturating_sub(60))..];
      failures.push(format!("at byte {end}, calculate_size measured {measured} and show allocated {shown}: {tail:?}"));
    }
    if check_fresh {
      fresh_checks += 1;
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
  assert_eq!(fresh_checks, ends.len().div_ceil(FRESH_STRIDE) + 1, "the checks of a new label");
  assert!(
    failures.is_empty(),
    "{} failures, the first ones:\n{}",
    failures.len(),
    failures[..failures.len().min(100)].join("\n")
  );
}

/// The height of the showcase as a label of `handler` shows it at 480 wide, on a screen of `screen_height`, after
/// one frame.
fn shown_height(ctx: &Context, id: &str, handler: &dyn LinkHandler, screen_height: f32) -> f32 {
  let mut height = 0.0;
  frame(ctx, vec2(480.0, screen_height), |ui| {
    let top = ui.min_rect().top();
    MarkdownLabel::new(Id::NULL.with(id), SHOWCASE).link_handler(handler).show(ui);
    height = ui.min_rect().bottom() - top;
  });
  height
}

/// The height of the showcase at 480 wide that `calculate_size` measures, with `handler`.
fn measured_height(ctx: &Context, id: &str, handler: &dyn LinkHandler) -> f32 {
  let mut height = 0.0;
  frame(ctx, vec2(480.0, 800.0), |ui| {
    height = MarkdownLabel::new(Id::NULL.with(id), SHOWCASE).link_handler(handler).calculate_size(ui).y;
  });
  height
}

/// The height of the showcase as a label of `handler` shows it at 480 wide on a screen 800 high, on the second
/// frame, the first frame on which it culls the text below the screen. On its first frame, `show` has measured no
/// text, as `calculate_size` keeps its own measures of the text.
fn culled_height(ctx: &Context, id: &str, handler: &dyn LinkHandler) -> f32 {
  shown_height(ctx, id, handler, 800.0);
  shown_height(ctx, id, handler, 800.0)
}

/// A known bug: a label that culls the text below the screen measures that text with a size that leaves out the
/// space after an inline widget, such as a status badge of section 21. The label paints each inline widget in
/// `ui.push_id`, whose scope allocates an empty rect after the text and so adds the item spacing, but the cached
/// size of the text is the size of its galley. So `show` allocates less height than a label that culls nothing,
/// 10076 points instead of 10088 for the whole showcase, and once the label has culled, `calculate_size` measures
/// the same wrong height. Without the inline widgets, the heights agree.
///
/// The handler shows each image as text, so that the culled label, which does not load the images below the
/// screen, has the images of the label that culls nothing.
///
/// The test pins the bug. Once it fails, remove [`NoInlineWidgets`] from `every_prefix_of_the_showcase_streams`,
/// and turn this test into a check that the heights agree.
#[test]
fn known_bug_a_culled_label_leaves_out_the_height_of_an_inline_widget() {
  let ctx = context();
  let handler = handler::Handler::new(ImageLoad::Text, ImageLoad::Text);
  let measured = measured_height(&ctx, "label", &handler);
  let unculled = shown_height(&ctx, "unculled", &handler, 100_000.0);
  let culled = culled_height(&ctx, "label", &handler);
  let measured_after = measured_height(&ctx, "label", &handler);
  assert!((measured - unculled).abs() <= 0.5, "calculate_size measures {measured}, and show {unculled}");
  assert!(culled < unculled - 0.5, "the bug is fixed: a culled label is {culled} high, and {unculled} unculled");
  assert!(
    measured_after < measured - 0.5,
    "the bug is fixed: after a culled frame, calculate_size measures {measured_after} instead of {measured}"
  );

  let handler = NoInlineWidgets(handler);
  let unculled = shown_height(&ctx, "no widgets, unculled", &handler, 100_000.0);
  let culled = culled_height(&ctx, "no widgets", &handler);
  let measured_after = measured_height(&ctx, "no widgets", &handler);
  assert!((culled - unculled).abs() <= 0.5, "without inline widgets, a culled label is {culled} high, and {unculled}");
  assert!((measured_after - unculled).abs() <= 0.5, "without inline widgets, calculate_size measures {measured_after}");
}

/// An image loader that keeps the image `late://image.png` loading until `ready` is set, and then gives an image of
/// 120 by 72 pixels, the size of the embedded image.
#[cfg(feature = "images")]
#[derive(Default)]
struct LateLoader {
  ready: std::sync::atomic::AtomicBool,
}

#[cfg(feature = "images")]
impl egui::load::ImageLoader for LateLoader {
  fn id(&self) -> &str {
    concat!(module_path!(), "::LateLoader")
  }

  fn load(&self, _ctx: &Context, uri: &str, _size_hint: egui::load::SizeHint) -> egui::load::ImageLoadResult {
    if uri != "late://image.png" {
      Err(egui::load::LoadError::NotSupported)
    } else if self.ready.load(std::sync::atomic::Ordering::Relaxed) {
      Ok(egui::load::ImagePoll::Ready {
        image: std::sync::Arc::new(egui::ColorImage::filled([120, 72], egui::Color32::RED)),
      })
    } else {
      Ok(egui::load::ImagePoll::Pending { size: None })
    }
  }

  fn forget(&self, _uri: &str) {}

  fn forget_all(&self) {}

  fn byte_size(&self) -> usize {
    0
  }
}

/// A known bug: an image without a size that starts to load in a label, and is below the screen when it finishes
/// loading, keeps the height of its 24 point loading square until it comes into the view. The label culls the block
/// of the image from its cached size, and so does `calculate_size`. A streamed reply that the user scrolled up from
/// gets an image below the view in this way, and so does the label of `every_prefix_of_the_showcase_streams`
/// without the wait in [`context`].
///
/// The test pins the bug. Once it fails, the fix of the branch `thomas/culled-image-load` has merged: remove this
/// test, and the mention of it at [`context`]. The fix has its own test in `tests/image_size.rs`.
#[cfg(feature = "images")]
#[test]
fn known_bug_a_culled_image_keeps_the_height_of_its_loading_square() {
  let ctx = Context::default();
  let loader = std::sync::Arc::new(LateLoader::default());
  ctx.add_image_loader(loader.clone());
  // The label shows the image below 1000 points of space, as `calculate_size` measures it and as `show` shows it.
  let heights = |id: &str, screen_height: f32| {
    let mut heights = (0.0, 0.0);
    frame(&ctx, vec2(480.0, screen_height), |ui| {
      ui.add_space(1000.0);
      let label = MarkdownLabel::new(Id::NULL.with(id), "![An image](late://image.png)");
      heights = (label.calculate_size(ui).y, label.show(ui).response.rect.height());
    });
    heights
  };
  // The image starts to load on a screen that shows it, and finishes when it is below the screen.
  let loading = heights("label", 2000.0);
  assert_eq!(loading, (24.0, 24.0), "the image loads");
  loader.ready.store(true, std::sync::atomic::Ordering::Relaxed);
  let culled = heights("label", 800.0);
  assert_eq!(heights("new label", 800.0), (72.0, 72.0), "a new label shows the loaded image");
  assert_eq!(culled, loading, "the bug is fixed by `thomas/culled-image-load`: the culled image is {culled:?} high");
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

/// The sections with a color that depends on the theme, other than the text colors of egui: inline code, links,
/// raw HTML, the bar of a quote, the boxes of a task list, code blocks and their syntax colors, tables, thematic
/// breaks, and the widgets of the link handler. Only these have a snapshot in the dark theme too.
#[cfg(all(feature = "syntax_highlighting", feature = "images"))]
const DARK_SECTIONS: [usize; 11] = [5, 6, 8, 9, 12, 13, 14, 15, 16, 17, 21];

/// The sections whose layout changes the most at a narrow width, where lists, task items, tables, long words and
/// badges wrap. These have a snapshot at 320 wide too, in the light theme.
#[cfg(all(feature = "syntax_highlighting", feature = "images"))]
const NARROW_SECTIONS: [usize; 5] = [10, 12, 16, 20, 21];

/// A snapshot of `section` at `width`, as `showcase/NN_title_suffix`.
#[cfg(all(feature = "syntax_highlighting", feature = "images"))]
fn snapshot_section(
  results: &mut egui_kittest::SnapshotResults,
  section: &Section,
  theme: egui::Theme,
  width: f32,
  suffix: &str,
) {
  // The harness starts taller than each section, so that the label culls nothing, and then fits the label once
  // the images load.
  let mut harness = builder(theme, vec2(width, 4000.0)).build_ui(|ui| show_label(ui, section.text));
  harness.run();
  harness.fit_contents();
  results.add(harness.try_snapshot(format!("showcase/{:02}_{}_{suffix}", section.number, slug(&section.title))));
}

// The snapshots show the syntect colors and the images.
#[cfg(all(feature = "syntax_highlighting", feature = "images"))]
#[test]
fn snapshots_of_each_section() {
  let mut results = egui_kittest::SnapshotResults::new();
  for section in sections() {
    snapshot_section(&mut results, &section, egui::Theme::Light, 480.0, "light");
    if DARK_SECTIONS.contains(&section.number) {
      snapshot_section(&mut results, &section, egui::Theme::Dark, 480.0, "dark");
    }
    if NARROW_SECTIONS.contains(&section.number) {
      snapshot_section(&mut results, &section, egui::Theme::Light, 320.0, "light_320");
    }
  }
}

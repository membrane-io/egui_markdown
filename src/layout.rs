//! The [`LayoutJob`] of a list of tokens.

use std::sync::Arc;

use egui::{
  text::LayoutJob, Align, Color32, CursorIcon, FontFamily, FontId, Response, Sense, Stroke, TextFormat, TextStyle, Ui,
};

use egui::epaint::text::{ByteIndex, ByteRangeExt as _, Galley};

use crate::link::LinkHandler;
use crate::style::{InlineCodeStyle, MarkdownStyle};
use crate::types::Token;

/// The row height (`TextFormat::line_height`) of a section in the font `font_id`: `min_height`, or the egui
/// row height of the font when that is taller. egui centers the text in a row that is taller than the font,
/// so the extra height is space between two rows. A heading or large inline code gets a row as tall as its
/// font, so that its glyphs do not overlap the rows above and below it.
fn section_line_height(ui: &Ui, font_id: &FontId, min_height: f32) -> f32 {
  min_height.max(ui.ctx().fonts_mut(|f| f.row_height(font_id)))
}

/// The row height of the body text of a label that sets its text in `font_id`. Every section in that font, a blank
/// row included, has this height.
pub(crate) fn body_line_height(ui: &Ui, font_id: &FontId, style: &MarkdownStyle) -> f32 {
  section_line_height(ui, font_id, style.line_height_ratio * font_id.size)
}

/// A list marker is right-aligned in a slot as wide as this string in the body font, so that the bullets
/// and the numbers of one nesting level start their text at the same x.
const MARKER_SLOT_REFERENCE: &str = "99. ";

/// The [`LayoutJob`] of a list of tokens, and what the label needs to paint it and to react to it.
#[derive(Clone)]
pub struct LayoutResult {
  /// The job, which egui shapes into a galley.
  pub job: LayoutJob,
  /// The index of the token of each section of the job.
  pub section_to_token: Vec<usize>,
  /// The character range `(start, end)` of each code block in the text of the job.
  pub code_block_spans: Vec<(usize, usize)>,
  /// The source text and the language of each code block.
  pub code_block_info: Vec<(String, String)>,
  /// The indices of the tokens that the job leaves out, because the label renders them as separate widgets:
  /// tables, images, blockquote markers, block widget links and scrolling code blocks.
  pub segment_breaks: Vec<usize>,
  /// The character index of the space that holds each horizontal rule.
  pub hr_positions: Vec<usize>,
  /// The task list boxes: `(char_index, checked, scale)`. `char_index` is the start of the transparent `[x]`
  /// or `[ ]` that holds the box, and `scale` is the size of the label font divided by the size of the body
  /// font. The slot of the placeholder is as wide as the box, and the ` ` after the placeholder starts at the
  /// end of the slot. The label paints each box in its slot after it places the galley.
  pub task_boxes: Vec<(usize, bool, f32)>,
  /// The inline widgets: `(start_char, end_char, token_index, font)`, with the font that
  /// [`LinkHandler::layout_link`] received. The [`LinkHandler`] paints each widget over its transparent
  /// characters after the label places the galley.
  pub inline_widget_spans: Vec<(usize, usize, usize, FontId)>,
}

/// The index of the section of `job` that holds the character at `char_index`.
#[inline]
pub fn section_for_char(job: &LayoutJob, char_index: u32) -> Option<u32> {
  let mut offset = 0u32;
  for (section_idx, section) in job.sections.iter().enumerate() {
    let section_text = &job.text[section.byte_range.as_usize()];
    let char_count = section_text.chars().count() as u32;
    if char_index < offset + char_count {
      return Some(section_idx as u32);
    }
    offset += char_count;
  }
  None
}

/// Give `format` the text color and the background of inline code.
///
/// The margin, corner radius and stroke of the background come from [`egui::Visuals::code`].
#[inline]
pub fn apply_inline_code_bg(format: &mut TextFormat, visuals: &egui::Visuals, inline_style: &InlineCodeStyle) {
  let dark_mode = visuals.dark_mode;
  format.color = inline_style.color(dark_mode);
  format.background = inline_style.background(dark_mode);
  format.expand_bg = inline_style.expand_bg;
  format.background_margin = visuals.code.margin;
  format.background_corner_radius = visuals.code.corner_radius;
  format.background_stroke = visuals.code.stroke;
}

/// Set the font family of inline code to [`FontFamily::Monospace`], as a code block has. When `bold` is
/// true, inline code uses the `"mono-bold"` family if the app registers one. Without it, bold inline
/// code keeps the regular monospace family. The size does not change, so inline code in a heading has
/// the size of the heading.
pub(crate) fn apply_inline_code_font(format: &mut TextFormat, ui: &Ui, bold: bool) {
  let mono_bold = if bold { registered_family(ui, "mono-bold") } else { None };
  format.font_id.family = mono_bold.unwrap_or(FontFamily::Monospace);
}

/// The family `name` when the app registers it with egui, else `None`.
fn registered_family(ui: &Ui, name: &str) -> Option<FontFamily> {
  let family = FontFamily::Name(name.into());
  ui.ctx().fonts(|f| f.families().contains(&family)).then_some(family)
}

#[inline]
fn text_format(font_id: FontId, color: Color32, line_height: f32) -> TextFormat {
  TextFormat { font_id, color, valign: Align::BOTTOM, line_height: Some(line_height), ..Default::default() }
}

/// What [`append_link_to_job`] appended for a link.
#[derive(Default)]
pub struct LinkAppend {
  /// True when the [`LinkHandler`] makes the link a block widget. Then the function appends no section, and
  /// the caller renders the link with [`LinkHandler::block_widget`].
  pub is_block_widget: bool,
  /// The character range `(start, end)` of an inline widget in the text of the job, or `None` for a link
  /// that is not an inline widget.
  pub inline_widget_span: Option<(usize, usize)>,
  /// The number of sections that the function appended for the link.
  pub sections_added: usize,
}

/// Append a link to `job`, in the order of [`LinkHandler`]: a block widget, an inline widget, the sections of
/// `layout_link`, the color of `link_style`, and else `link_color`.
///
/// The caller maps the appended sections to the token of the link ([`LinkAppend::sections_added`]).
#[allow(clippy::too_many_arguments)]
pub fn append_link_to_job(
  ui: &Ui,
  job: &mut LayoutJob,
  text: &str,
  href: &str,
  font_id: &FontId,
  base_format: &TextFormat,
  link_color: Color32,
  link_handler: Option<&dyn LinkHandler>,
) -> LinkAppend {
  append_handler_link(ui, job, text, href, font_id, base_format, link_color, link_handler).unwrap_or_else(|| {
    append_plain_link(job, text, font_id, base_format, plain_link_color(href, link_color, link_handler))
  })
}

/// Append a link that the [`LinkHandler`] takes over: a block widget, an inline widget, or the sections of
/// `layout_link`. `None`, with nothing appended, when there is no handler or it takes over none of these.
#[allow(clippy::too_many_arguments)]
fn append_handler_link(
  ui: &Ui,
  job: &mut LayoutJob,
  text: &str,
  href: &str,
  font_id: &FontId,
  base_format: &TextFormat,
  link_color: Color32,
  link_handler: Option<&dyn LinkHandler>,
) -> Option<LinkAppend> {
  let handler = link_handler?;
  if handler.is_block_widget(href) {
    return Some(LinkAppend { is_block_widget: true, ..LinkAppend::default() });
  }
  if let Some(widget_size) = handler.inline_widget_size(href, font_id) {
    let start_char = job.text.chars().count();
    let before = job.sections.len();
    let added = if handler.layout_link(ui, text, href, job, font_id, Color32::TRANSPARENT) {
      let added = job.sections.len() - before;
      for section in &mut job.sections[before..] {
        section.format.line_height = Some(widget_size.y);
      }
      added
    } else {
      // The placeholder is transparent, with no italics, background or line, which would show around the widget.
      let format = TextFormat {
        font_id: FontId::monospace(font_id.size),
        color: Color32::TRANSPARENT,
        line_height: Some(widget_size.y),
        italics: false,
        background: Color32::TRANSPARENT,
        underline: Stroke::NONE,
        strikethrough: Stroke::NONE,
        ..base_format.clone()
      };
      push_section(job, text, 0.0, format);
      1
    };
    let end_char = job.text.chars().count();
    return Some(LinkAppend {
      is_block_widget: false,
      inline_widget_span: Some((start_char, end_char)),
      sections_added: added,
    });
  }
  let before = job.sections.len();
  if !handler.layout_link(ui, text, href, job, font_id, link_color) {
    return None;
  }
  // A section with no line height gets the row height of the text around the link, or of its own font when that
  // is taller, so that a row that holds only the link is as tall as a row of text.
  if let Some(line_height) = base_format.line_height {
    for section in &mut job.sections[before..] {
      if section.format.line_height.is_none() {
        section.format.line_height = Some(section_line_height(ui, &section.format.font_id, line_height));
      }
    }
  }
  Some(LinkAppend { is_block_widget: false, inline_widget_span: None, sections_added: job.sections.len() - before })
}

/// The color of a link that the [`LinkHandler`] does not take over: the color of [`LinkHandler::link_style`], else
/// `link_color`.
fn plain_link_color(href: &str, link_color: Color32, link_handler: Option<&dyn LinkHandler>) -> Color32 {
  link_handler.and_then(|handler| handler.link_style(href)).and_then(|s| s.color).unwrap_or(link_color)
}

/// Append `text` of a link as one section in `color`.
fn append_plain_link(
  job: &mut LayoutJob,
  text: &str,
  font_id: &FontId,
  base_format: &TextFormat,
  color: Color32,
) -> LinkAppend {
  let format = TextFormat { font_id: font_id.clone(), color, ..base_format.clone() };
  push_section(job, text, 0.0, format);
  LinkAppend { is_block_widget: false, inline_widget_span: None, sections_added: 1 }
}

/// The link tokens of the link that `tokens[index]` is a run of: the link tokens next to it with its href and its
/// title. The parser gives a link with formatted text as a token for each run, as `[a **b**](url)` gives `a ` and
/// `b`, and puts an empty text between two links next to each other, so that the runs of one link are its tokens.
pub(crate) fn link_runs(tokens: &[Token<'_>], index: usize) -> std::ops::RangeInclusive<usize> {
  let same_link = |token: &Token<'_>| match (token, &tokens[index]) {
    (Token::Link { href, title, .. }, Token::Link { href: target_href, title: target_title, .. }) => {
      href == target_href && title == target_title
    }
    _ => false,
  };
  let first = (0..index).rev().take_while(|&at| same_link(&tokens[at])).last().unwrap_or(index);
  let last = (index + 1..tokens.len()).take_while(|&at| same_link(&tokens[at])).last().unwrap_or(index);
  first..=last
}

/// Whether `tokens[index]` is a run of a link after its first run. The parser puts an empty text between two links
/// next to each other, so a link token right after a link token is a later run of the same link.
pub(crate) fn is_later_link_run(tokens: &[Token<'_>], index: usize) -> bool {
  index.checked_sub(1).is_some_and(|before| matches!(tokens[before], Token::Link { .. }))
}

/// The text of the whole link of the runs `runs`.
pub(crate) fn link_text<'t>(
  tokens: &'t [Token<'_>],
  runs: std::ops::RangeInclusive<usize>,
) -> std::borrow::Cow<'t, str> {
  if runs.start() == runs.end() {
    std::borrow::Cow::Borrowed(tokens[*runs.start()].text())
  } else {
    std::borrow::Cow::Owned(tokens[runs].iter().map(Token::text).collect())
  }
}

/// The style of the whole link of the runs `runs`, which the [`LinkHandler`] gets: the style around the link, and
/// the bold and the italic that cover all the text of the link. Inline code and strikethrough are never part of
/// it. A code span cannot hold a link, so code in a link is always inside it, and the handler shows a link that it
/// takes over in a font of text, as before the link had runs.
fn link_runs_style(tokens: &[Token<'_>], runs: std::ops::RangeInclusive<usize>) -> crate::types::TokenStyle {
  let mut styles = tokens[runs].iter().filter_map(|token| match token {
    Token::Link { style, .. } => Some(style),
    _ => None,
  });
  let mut common = styles.next().cloned().unwrap_or_default();
  for style in styles {
    common.bold &= style.bold;
    common.italic &= style.italic;
  }
  common.inline_code = false;
  common.strikethrough = false;
  common
}

/// Append `text` to `job` as a new section. `LayoutJob::append` merges the text into the last section when the
/// formats are equal, and each section must stay separate so that it maps to one token.
fn push_section(job: &mut LayoutJob, text: &str, leading_space: f32, format: TextFormat) {
  push_section_with_wrap_indent(job, text, leading_space, 0.0, format);
}

/// As [`push_section`]. When `text` starts a paragraph, the rows that paragraph wraps onto start at
/// `wrap_indent`.
fn push_section_with_wrap_indent(
  job: &mut LayoutJob,
  text: &str,
  leading_space: f32,
  wrap_indent: f32,
  format: TextFormat,
) {
  let start = job.text.len();
  job.text.push_str(text);
  #[allow(clippy::useless_conversion)]
  job.sections.push(egui::text::LayoutSection {
    leading_space: leading_space.into(),
    wrap_indent,
    byte_range: egui::text::ByteIndex(start)..egui::text::ByteIndex(job.text.len()),
    format,
  });
}

/// The tooltip text of a link: the hover text of `handler`, else `title`, else the href when
/// [`egui::Style::url_in_tooltip`] is set, as egui's `Hyperlink` does. An empty href, which heal gives
/// until the URL arrives, gives no tooltip.
pub(crate) fn link_tooltip(
  ui: &Ui,
  handler: Option<&dyn LinkHandler>,
  href: &str,
  title: Option<&str>,
) -> Option<String> {
  if let Some(text) = handler.and_then(|handler| handler.hover_text(href)) {
    Some(text)
  } else if let Some(title) = title {
    Some(title.to_owned())
  } else if ui.style().url_in_tooltip && !href.is_empty() {
    Some(href.to_owned())
  } else {
    None
  }
}

/// Open a link after a click on it. The label calls [`LinkHandler::click`], and opens the href when the handler
/// does not use the click.
///
/// A healed link has an empty href until its URL arrives, and a click on it opens nothing.
pub(crate) fn open_link(ui: &mut Ui, response: &Response, handler: Option<&dyn LinkHandler>, text: &str, href: &str) {
  if href.is_empty() {
    return;
  }
  let handled = handler.is_some_and(|handler| handler.click(text, href, ui));
  if !handled {
    crate::link::open_clicked_url(ui, response, href);
  }
}

/// Render one link as a separate widget in `ui`, as a table cell does. Return whether the link received a
/// click. A block widget handles its own click, so the return value for a block widget is `false`.
///
/// The link uses the [`LinkHandler`]: a block widget, an inline widget, the sections of `layout_link`,
/// `link_style`, the hover underline, the tooltip and the click. The tooltip and the click are the same as
/// for a link in a galley. When `interactable` is `false`, the link has no hover and no click, as a link in
/// the galley of a label that is not interactable.
#[allow(clippy::too_many_arguments)]
pub fn render_link_in_ui(
  ui: &mut Ui,
  text: &str,
  href: &str,
  title: Option<&str>,
  font_id: &FontId,
  base_format: &TextFormat,
  link_color: Color32,
  link_handler: Option<&dyn LinkHandler>,
  interactable: bool,
) -> bool {
  if let Some(handler) = link_handler {
    if handler.is_block_widget(href) && handler.block_widget(ui, text, href).is_some() {
      return false;
    }
  }

  let mut job = LayoutJob::default();
  let info = append_link_to_job(ui, &mut job, text, href, font_id, base_format, link_color, link_handler);

  let galley = ui.fonts_mut(|f| f.layout_job(job));
  let size = galley.size();
  let (rect, mut response) = ui.allocate_exact_size(size, if interactable { Sense::click() } else { Sense::hover() });
  ui.painter().galley(rect.min, galley.clone(), link_color);

  let is_inline_widget = info.inline_widget_span.is_some();
  if let (Some((start, end)), Some(handler)) = (info.inline_widget_span, link_handler) {
    let rows = crate::label::inline_widget_rows(&galley, rect.min, start..end);
    ui.push_id(("link_widget", href), |ui| {
      handler.paint_inline_widget(ui, text, href, font_id, &rows);
    });
  }

  if interactable && response.hovered() {
    ui.output_mut(|out| out.cursor_icon = CursorIcon::PointingHand);
    if !is_inline_widget {
      let link_style = link_handler.and_then(|h| h.link_style(href));
      if link_style.as_ref().is_none_or(|style| style.underline) {
        let underline_color = link_style.and_then(|style| style.color).unwrap_or(link_color);
        ui.painter().line_segment([rect.left_bottom(), rect.right_bottom()], Stroke::new(1.0_f32, underline_color));
      }
      // An inline widget gets no tooltip, as in a galley.
      if let Some(tooltip) = link_tooltip(ui, link_handler, href, title) {
        response = response.on_hover_text_at_pointer(tooltip);
      }
    }
  }

  let clicked = interactable && crate::link::link_clicked(&response);
  if clicked {
    open_link(ui, &response, link_handler, text, href);
  }
  clicked
}

/// Whether the app registers a `"bold"` font family.
fn has_bold_font(ui: &Ui) -> bool {
  registered_family(ui, "bold").is_some()
}

/// Apply bold styling. Use the bold font family when it is registered, and the strong text color when it is not.
#[inline]
fn apply_bold(format: &mut TextFormat, ui: &Ui, has_bold: bool) {
  if has_bold {
    format.font_id.family = FontFamily::Name("bold".into());
  } else {
    format.color = ui.visuals().strong_text_color();
  }
}

/// The format of text with the inline `style`: bold, italic, strikethrough, the heading size, the
/// inline code colors and font. Text in a font other than the font of `base_format` gets the row height
/// of its font when that is taller than `body_line_height`.
fn styled_format(
  base_format: &TextFormat,
  body_line_height: f32,
  style: &crate::types::TokenStyle,
  ui: &Ui,
  bold_available: bool,
  color: Color32,
  markdown_style: &MarkdownStyle,
) -> TextFormat {
  let mut format = base_format.clone();
  if style.bold {
    apply_bold(&mut format, ui, bold_available);
  }
  if style.italic {
    format.italics = true;
  }
  if style.strikethrough {
    format.strikethrough = Stroke::new(1.0_f32, color);
  }
  if let Some(level) = style.heading {
    format.color = ui.visuals().strong_text_color();
    apply_bold(&mut format, ui, bold_available);
    let idx = (level as usize).saturating_sub(1).min(5);
    format.font_id.size *= markdown_style.heading.scales[idx];
  }
  if style.inline_code {
    apply_inline_code_bg(&mut format, ui.visuals(), &markdown_style.inline_code);
    apply_inline_code_font(&mut format, ui, style.bold || style.heading.is_some());
  }
  if format.font_id != base_format.font_id {
    format.line_height = Some(section_line_height(ui, &format.font_id, body_line_height));
  }
  format
}

/// The width in points of the whitespace at the start of each line of `text`, in the code font.
fn code_line_indents(ui: &Ui, text: &str, code_font_size: f32) -> Vec<f32> {
  let font_id = FontId::monospace(code_font_size);
  ui.ctx().fonts_mut(|f| {
    text
      .split('\n')
      .map(|line| line.chars().take_while(|c| c.is_whitespace()).map(|c| f.glyph_width(&font_id, c)).sum())
      .collect()
  })
}

/// The horizontal layout of a list marker: the space before it, its font and width, and the space after it.
pub(crate) struct MarkerLayout {
  pub leading: f32,
  pub marker_font: FontId,
  pub marker_width: f32,
  pub trailing: f32,
}

/// Lay out `marker` for an item at `indent_level` inside `blockquote_depth` quotes, in a label that
/// sets its text in `font_id`.
pub(crate) fn marker_layout(
  ui: &Ui,
  marker: &str,
  font_id: &FontId,
  indent_level: usize,
  blockquote_depth: u32,
  style: &MarkdownStyle,
) -> MarkerLayout {
  let list = &style.list;
  let is_ordered = marker.trim_start().starts_with(|c: char| c.is_ascii_digit());
  let nudge = if is_ordered { list.number_nudge } else { list.bullet_nudge };
  let mut marker_font = font_id.clone();
  if !is_ordered {
    marker_font.size *= list.bullet_scale;
  }
  let (marker_width, slot_width) = ui.ctx().fonts_mut(|f| {
    let marker_width: f32 = marker.chars().map(|c| f.glyph_width(&marker_font, c)).sum();
    let slot_width: f32 = MARKER_SLOT_REFERENCE.chars().map(|c| f.glyph_width(font_id, c)).sum();
    (marker_width, slot_width)
  });
  // `indent_level` is 1-based, so a top-level item gets no nesting indent. Each level starts its
  // marker slot at the x of the text of the level above it.
  let nesting = (indent_level as f32 - 1.0).max(0.0) * (slot_width + list.gap)
    + blockquote_depth as f32 * style.blockquote.indent_per_depth;
  // Right-align the marker inside a fixed slot so every item at this level starts its text
  // at the same x, whatever its marker. A marker wider than the slot keeps its own width
  // rather than reaching left of the item, which would paint outside the widget.
  let leading = (nesting + slot_width - nudge - marker_width).max(0.0);
  // The nudge and the gap are made up after the marker, so moving a marker never moves text.
  let trailing = nesting + slot_width + list.gap - leading - marker_width;
  MarkerLayout { leading, marker_font, marker_width, trailing }
}

/// The x of the item text, when `previous` is a [`Token::ListMarker`]: the empty marker that the parser puts
/// before a code block or a quote in a list item, or the marker of an item that starts with the block. `None` for
/// any other token.
pub(crate) fn item_block_indent(
  ui: &Ui,
  previous: Option<&Token<'_>>,
  font_id: &FontId,
  blockquote_depth: u32,
  style: &MarkdownStyle,
) -> Option<f32> {
  match previous {
    Some(Token::ListMarker { marker, indent_level }) => {
      let MarkerLayout { leading, marker_width, trailing, .. } =
        marker_layout(ui, marker, font_id, *indent_level, blockquote_depth, style);
      Some(leading + marker_width + trailing.max(0.0))
    }
    _ => None,
  }
}

/// The height of the blank row that the newline `tokens[index]` ends, when a code block in the galley is next to
/// the row. `None` for any other newline.
///
/// The background of a code block reaches into the blank row above and below it by the padding of the block. The
/// row holds that padding and the space that the segmented path puts between two blocks, so the background has the
/// same space around it as the frame of a scrolling code block. A row between two code blocks holds the padding of
/// both.
fn code_block_gap_row(
  ui: &Ui,
  tokens: &[Token<'_>],
  index: usize,
  scroll_code_blocks: bool,
  style: &MarkdownStyle,
) -> Option<f32> {
  if scroll_code_blocks || index == 0 || !matches!(tokens[index - 1], Token::Newline) {
    return None;
  }
  let after_code = index >= 2 && matches!(tokens[index - 2], Token::CodeBlock { .. });
  // A code block in a list item comes after an empty marker, or after the marker of an item that starts with it.
  let before_code = tokens[index + 1..]
    .iter()
    .find(|token| !token.is_list_marker())
    .is_some_and(|token| matches!(token, Token::CodeBlock { .. }));
  if !after_code && !before_code {
    return None;
  }
  let padding = &style.code_block.padding;
  let mut height = ui.spacing().item_spacing.y + style.block_spacing;
  if after_code {
    height += padding[3];
  }
  if before_code {
    height += padding[1];
  }
  Some(height)
}

/// Whether `tokens` hold a token that [`build_layout`] puts in [`LayoutResult::segment_breaks`], so that the
/// label must take the segmented path.
///
/// It must agree with each `segment_breaks.push` in [`build_layout`]. It reads only the tokens, so the label
/// chooses the path before it builds a layout.
pub fn needs_segmentation(
  tokens: &[Token<'_>],
  scroll_code_blocks: bool,
  link_handler: Option<&dyn LinkHandler>,
) -> bool {
  tokens.iter().enumerate().any(|(index, token)| match token {
    Token::CodeBlock { .. } => scroll_code_blocks,
    // The handler answers for a link at its first run.
    Token::Link { href, .. } => {
      !is_later_link_run(tokens, index) && link_handler.is_some_and(|h| h.is_block_widget(href))
    }
    Token::Image { .. } | Token::Table(_) | Token::BlockquoteStart | Token::BlockquoteEnd => true,
    _ => false,
  })
}

/// The least number of bytes of text in one part of a job that [`shape`] splits.
const PART_BYTES: usize = 1024;

/// Shape `job` into a galley, as `Fonts::layout_job` does. A long job without a row limit is shaped in parts
/// that egui caches one by one, so that a job that changes only at its end, as a streamed reply does, shapes
/// only its last part again.
///
/// `build_layout` turns off the paragraph cache of egui, because egui shapes each paragraph without the `\n` that
/// ends it, and the format of that `\n` sets the height of its row here. This split keeps each `\n`: it splits
/// only after a `\n` that ends a section, so that no section spans two parts, and the `\n` stays at the end of the
/// row it ends. egui adds an empty row after a part that ends with `\n`. The split removes that row, so that the
/// rows of the parts are the rows that egui makes of the whole job.
pub(crate) fn shape(ui: &Ui, job: LayoutJob) -> Arc<Galley> {
  crate::probe::scope!("md::shape");
  let ends = part_ends(&job);
  if ends.len() < 2 {
    return ui.fonts_mut(|f| f.layout_job(job));
  }
  // A galley holds positions in the font atlas and pixel sizes, so an entry holds the fonts epoch and the scale.
  let context = (crate::label::fonts_epoch(ui.ctx()), ui.ctx().pixels_per_point().to_bits());
  let pass = ui.ctx().cumulative_pass_nr();
  let cache_id = egui::Id::unique("egui_markdown_shape");
  let mut cache = ui.data_mut(|d| std::mem::take(d.get_temp_mut_or_default::<ShapeCache>(cache_id)));

  // A comparison, not a hash: a text that grew differs in its length, and a text that did not change compares as
  // fast as memory reads.
  let galley = if let Some(entry) = cache.0.iter_mut().find(|e| e.context == context && *e.galley.job == job) {
    entry.used_in_pass = pass;
    Arc::clone(&entry.galley)
  } else {
    let job = Arc::new(job);
    let mut parts = Vec::with_capacity(ends.len());
    let mut joined = Vec::with_capacity(ends.len());
    let (mut start, mut section) = (0, 0);
    for (i, &end) in ends.iter().enumerate() {
      // A section that starts at the end of a part, such as an empty section with the indent of a list item, is in
      // the next part, because it applies to the row after the `\n`.
      let last = i + 1 == ends.len();
      let first_section = section;
      while job.sections.get(section).is_some_and(|s| s.byte_range.start.0 < end || last) {
        section += 1;
      }
      let sections = &job.sections[first_section..section];
      // The part at this place in an earlier join, if it holds the same text and sections.
      let cached = cache
        .0
        .iter()
        .filter(|e| e.context == context)
        .filter_map(|e| e.parts.get(i))
        .find(|part| part_matches(&job, start..end, sections, i == 0, &part.job))
        .cloned();
      let galley = cached.unwrap_or_else(|| {
        let part = LayoutJob {
          text: job.text[start..end].to_owned(),
          sections: sections
            .iter()
            .map(|s| {
              let range = ByteIndex(s.byte_range.start.0 - start)..ByteIndex(s.byte_range.end.0 - start);
              egui::text::LayoutSection { byte_range: range, ..s.clone() }
            })
            .collect(),
          wrap: job.wrap,
          first_row_min_height: if i == 0 { job.first_row_min_height } else { 0.0 },
          break_on_newline: job.break_on_newline,
          halign: job.halign,
          justify: job.justify,
          round_output_to_gui: job.round_output_to_gui,
          keep_trailing_whitespace: job.keep_trailing_whitespace,
        };
        ui.fonts_mut(|f| f.layout_job(part))
      });
      joined.push(if last { Arc::clone(&galley) } else { without_last_empty_row(Arc::clone(&galley)) });
      parts.push(galley);
      start = end;
    }
    let galley = Arc::new(join_parts(job, &joined, ui.ctx().pixels_per_point()));
    cache.0.push(ShapeEntry { context, galley: Arc::clone(&galley), parts, used_in_pass: pass });
    galley
  };
  // An entry that the last pass did not use belongs to a job that no label shows now.
  cache.0.retain(|e| e.used_in_pass + 1 >= pass);
  ui.data_mut(|d| d.insert_temp(cache_id, cache));
  galley
}

/// The galleys that [`shape`] made of the long jobs of the last two passes, and the galleys of their parts.
///
/// egui keeps a galley in its cache only while a pass uses it. A label that does not change gets its galley from
/// this cache, not from egui, so egui drops the galleys of the parts. This cache keeps them, so that when the text
/// changes again after a pause, as a streamed reply does, only the parts that changed are shaped again.
#[derive(Clone, Default)]
struct ShapeCache(Vec<ShapeEntry>);

#[derive(Clone)]
struct ShapeEntry {
  /// The fonts epoch and the bits of `pixels_per_point` of the galleys.
  context: (u64, u32),
  galley: Arc<Galley>,
  /// The galley of each part, with the empty row after its `\n`.
  parts: Vec<Arc<Galley>>,
  /// `Context::cumulative_pass_nr` of the last pass that used the entry.
  used_in_pass: u64,
}

/// Whether `part` is the job of the bytes `range` of `job`, with its `sections`, without a copy of them.
fn part_matches(
  job: &LayoutJob,
  range: std::ops::Range<usize>,
  sections: &[egui::text::LayoutSection],
  first: bool,
  part: &LayoutJob,
) -> bool {
  let start = range.start;
  part.text.as_str() == &job.text[range]
    && part.sections.len() == sections.len()
    && part.sections.iter().zip(sections).all(|(a, b)| {
      a.byte_range.start.0 + start == b.byte_range.start.0
        && a.byte_range.end.0 + start == b.byte_range.end.0
        && a.leading_space == b.leading_space
        && a.wrap_indent == b.wrap_indent
        && a.format == b.format
    })
    && part.wrap == job.wrap
    && part.first_row_min_height == if first { job.first_row_min_height } else { 0.0 }
    && part.break_on_newline == job.break_on_newline
    && part.halign == job.halign
    && part.justify == job.justify
    && part.round_output_to_gui == job.round_output_to_gui
    && part.keep_trailing_whitespace == job.keep_trailing_whitespace
}

/// Join the galleys of the parts of `job` as egui joins the galleys of its paragraphs, with the x of each row and the
/// rect that the layout of the whole job gives.
fn join_parts(job: Arc<LayoutJob>, parts: &[Arc<Galley>], pixels_per_point: f32) -> Galley {
  use egui::emath::GuiRounding as _;

  let mut galley = Galley::concat(job, parts, pixels_per_point);
  // `concat` rounds the x of each row to a pixel, and the layout of the whole job does not. A row that a wrap
  // indents by a fraction of a pixel then keeps its x.
  let xs = parts.iter().flat_map(|part| part.rows.iter().map(|row| row.pos.x));
  for (row, x) in galley.rows.iter_mut().zip(xs) {
    row.pos.x = x;
  }
  galley.mesh_bounds = galley
    .rows
    .iter()
    .fold(egui::Rect::NOTHING, |bounds, row| bounds | row.visuals.mesh_bounds.translate(row.pos.to_vec2()));
  // The rect of the whole job is the union of the rects of the parts, each at the y of its first row. egui rounds the
  // rect of each part as it rounds the rect of the whole job, from the rows before it rounds them.
  let mut rect = egui::Rect::ZERO;
  let mut first_row = 0;
  for part in parts {
    if let (Some(placed), Some(own)) = (galley.rows.get(first_row), part.rows.first()) {
      rect |= part.rect.translate(egui::vec2(0.0, placed.pos.y - own.pos.y));
    }
    first_row += part.rows.len();
  }
  // The y of a part is a whole pixel, which is not on the grid of the rounded rect at a fractional scale. egui rounds
  // the bottom of the rect of the whole job from the height of its last row before it rounds that height, and the
  // part holds only the rounded height, so at a fractional scale the bottom can differ by 1/32 point.
  galley.rect = if galley.job.round_output_to_gui { rect.round_ui() } else { rect };
  galley
}

/// The byte ends of the parts of `job` for [`shape`]: each part ends after a `\n` that ends a section, and holds at
/// least [`PART_BYTES`], except the last. One end, the end of the text, when the job is not split.
fn part_ends(job: &LayoutJob) -> Vec<usize> {
  let len = job.text.len();
  // A row limit counts the rows of the whole job, which the parts do not know.
  if job.wrap.max_rows != usize::MAX - 1 || !job.break_on_newline || len < 2 * PART_BYTES {
    return vec![len];
  }
  let mut ends = Vec::new();
  let mut start = 0;
  let mut previous_end = 0;
  for section in &job.sections {
    let (from, to) = (section.byte_range.start.0, section.byte_range.end.0);
    // The sections of a job from `build_layout` follow each other. Another job is shaped whole.
    if from != previous_end {
      return vec![len];
    }
    previous_end = to;
    // egui adds the right margin of the background of a section to the row after it, which a part does not know.
    let margin = section.format.background_margin.right != 0;
    if from < to && !margin && to - start >= PART_BYTES && to < len && job.text.as_bytes()[to - 1] == b'\n' {
      ends.push(to);
      start = to;
    }
  }
  if previous_end != len {
    return vec![len];
  }
  ends.push(len);
  ends
}

/// `galley` without the empty row that egui adds after a text that ends with `\n`.
fn without_last_empty_row(galley: Arc<Galley>) -> Arc<Galley> {
  if !galley.rows.last().is_some_and(|row| row.glyphs.is_empty()) || galley.rows.len() < 2 {
    return galley;
  }
  let mut galley = Arc::unwrap_or_clone(galley);
  galley.rows.pop();
  if let Some(last) = galley.rows.last() {
    galley.rect.max.y = last.pos.y + last.size.y;
  }
  Arc::new(galley)
}

/// Build the [`LayoutJob`] of `tokens`: one styled section for each run of text, and the
/// [`LayoutResult::segment_breaks`] of the tokens that the job leaves out.
///
/// `max_width` and `break_anywhere` are the first values of [`LayoutJob::wrap`]. A caller that caches the
/// job and leaves these values out of its cache key must write the current values into the job before egui
/// shapes it.
#[allow(clippy::too_many_arguments)]
pub fn build_layout(
  ui: &mut Ui,
  tokens: &[Token<'_>],
  font_id: FontId,
  color: Color32,
  max_rows: Option<u32>,
  max_width: f32,
  break_anywhere: bool,
  link_handler: Option<&dyn LinkHandler>,
  scroll_code_blocks: bool,
  style: &MarkdownStyle,
  code_theme: CodeThemeArg<'_>,
) -> LayoutResult {
  let code_font_size = style.code_font_size(ui.style());
  let style_ref = style;
  let hyperlink_color = ui.visuals().hyperlink_color;
  let bold_available = has_bold_font(ui);

  let mut job = LayoutJob::default();
  job.wrap.max_width = max_width;
  job.wrap.break_anywhere = break_anywhere;

  let mut section_to_token: Vec<usize> = Vec::new();
  let mut code_block_spans: Vec<(usize, usize)> = Vec::new();
  let mut code_block_info: Vec<(String, String)> = Vec::new();
  let mut segment_breaks: Vec<usize> = Vec::new();
  let mut blockquote_depth: u32 = 0;
  let mut hr_positions: Vec<usize> = Vec::new();
  let mut task_boxes: Vec<(usize, bool, f32)> = Vec::new();
  let mut inline_widget_spans: Vec<(usize, usize, usize, FontId)> = Vec::new();
  // The last token of the last link that the link handler took over, whose later runs add nothing.
  let mut handled_link_through: Option<usize> = None;
  // The color of the runs of the last link that the link handler did not take over.
  let mut plain_link_color_of_runs = hyperlink_color;
  // The section of the last list marker, whose wrap indent applies to its item.
  let mut marker_section: Option<usize> = None;

  // Every section in the label font, a blank row included, has the body row height.
  let body_line_height = body_line_height(ui, &font_id, style);
  let base_format = text_format(font_id.clone(), color, body_line_height);
  let transparent_format = TextFormat { color: Color32::TRANSPARENT, ..base_format.clone() };
  let hr_format = TextFormat { line_height: Some(style.horizontal_rule.height), ..transparent_format.clone() };

  // A finite row count, also without a row limit, turns off the paragraph split of egui (egui#5411).
  if let Some(n) = max_rows {
    job.wrap.max_rows = n as usize;
  } else {
    job.wrap.max_rows = usize::MAX - 1;
  }

  for (token_index, token) in tokens.iter().enumerate() {
    match token {
      Token::Newline => {
        // The newline that ends the row of a rule takes the height of the rule, so the row stays short.
        let after_rule = token_index.checked_sub(1).is_some_and(|i| matches!(tokens[i], Token::HorizontalRule));
        let format = if after_rule {
          hr_format.clone()
        } else if let Some(height) = code_block_gap_row(ui, tokens, token_index, scroll_code_blocks, style_ref) {
          TextFormat { line_height: Some(height), ..base_format.clone() }
        } else {
          base_format.clone()
        };
        push_section(&mut job, "\n", 0.0, format);
        section_to_token.push(token_index);
      }
      Token::Text { text, style } => {
        // Text that starts a row drops its leading spaces. Only a block that splits a paragraph, such as
        // a block widget or an image, leaves them there, as in the " after" of "before [w](widget) after".
        let at_row_start = job.text.is_empty() || job.text.ends_with('\n');
        let text = if at_row_start { text.trim_start() } else { text.as_ref() };
        if text.is_empty() {
          continue;
        }
        let format = styled_format(&base_format, body_line_height, style, ui, bold_available, color, style_ref);
        push_section(&mut job, text, 0.0, format);
        section_to_token.push(token_index);
      }
      Token::CodeBlock { text, language } => {
        if scroll_code_blocks {
          segment_breaks.push(token_index);
        } else {
          let lang = language.as_deref().unwrap_or(style_ref.default_code_language.as_str());
          let padded_text = pad_code_body(text);

          let highlighted_job = inline_code_job(ui, text, &padded_text, lang, code_font_size, code_theme);

          let start_char = job.text.chars().count();
          // In a list item, every line starts at the x of the item text. The marker before the block, the empty
          // marker before a later block of the item or the marker of an item that starts with the block, already
          // moves the first line there.
          let previous = token_index.checked_sub(1).map(|i| &tokens[i]);
          let indent = item_block_indent(ui, previous, &font_id, blockquote_depth, style_ref).unwrap_or(0.0);
          // The marker of an item that starts with the block holds the first glyph of the first line, so its wrap
          // indent applies to that line.
          let on_marker_row = previous.is_some_and(|token| token.is_list_marker() && !token.text().is_empty());
          // The left padding of the background is in the layout, after the pad space that starts each line.
          // The pad space stays at the x where the row starts, because a leading space before the first
          // glyph of a paragraph changes how egui wraps the paragraph.
          let pad_left = style_ref.code_block.padding[0];

          {
            // Each source line is its own paragraph. The section that starts a line indents the
            // wrapped rows of that line by its leading whitespace and by the left padding.
            let line_indents = code_line_indents(ui, &padded_text, code_font_size);
            if let Some(marker) = marker_section.filter(|_| on_marker_row).and_then(|index| job.sections.get_mut(index))
            {
              marker.wrap_indent = indent + pad_left + line_indents.first().copied().unwrap_or(0.0);
            }
            let mut line_index = 0usize;
            let mut at_line_start = true;
            // The left padding that the next text of the line starts with.
            let mut pending_pad = 0.0;
            for section in highlighted_job.sections {
              let section_text = &highlighted_job.text[section.byte_range.as_usize()];
              for mut part in section_text.split_inclusive('\n') {
                if at_line_start {
                  let leading_space = if line_index > 0 { indent } else { 0.0 };
                  let wrap_indent = indent + pad_left + line_indents.get(line_index).copied().unwrap_or(0.0);
                  // `pad_code_body` starts each line with one space.
                  let (pad, rest) = if part.starts_with(' ') { part.split_at(1) } else { ("", part) };
                  push_section_with_wrap_indent(&mut job, pad, leading_space, wrap_indent, section.format.clone());
                  section_to_token.push(token_index);
                  pending_pad = pad_left;
                  part = rest;
                }
                at_line_start = part.ends_with('\n');
                if at_line_start {
                  line_index += 1;
                }
                if part.is_empty() {
                  continue;
                }
                let leading_space = std::mem::take(&mut pending_pad);
                push_section_with_wrap_indent(&mut job, part, leading_space, 0.0, section.format.clone());
                section_to_token.push(token_index);
              }
            }
          }
          let end_char = job.text.chars().count();
          code_block_spans.push((start_char, end_char));
          code_block_info.push((text.to_string(), lang.to_string()));
        }
      }
      Token::ListMarker { marker, indent_level } => {
        let MarkerLayout { leading, marker_font, marker_width, trailing } =
          marker_layout(ui, marker, &font_id, *indent_level, blockquote_depth, style_ref);
        let marker_format = TextFormat { font_id: marker_font, ..base_format.clone() };

        // Wrapped rows of the item resume where its text starts.
        let text_start = leading + marker_width + trailing.max(0.0);

        push_section(&mut job, "", leading, base_format.clone());
        section_to_token.push(token_index);

        // The marker holds the first character of the item, so its wrap indent applies to the whole item.
        marker_section = Some(job.sections.len());
        push_section_with_wrap_indent(&mut job, marker.as_ref(), 0.0, text_start, marker_format);
        section_to_token.push(token_index);

        if trailing > 0.0 {
          push_section(&mut job, "", trailing, base_format.clone());
          section_to_token.push(token_index);
        }
      }
      Token::Link { text, href, style, .. } => {
        if handled_link_through.is_some_and(|last| token_index <= last) {
          continue;
        }
        // A link takes the size, weight and slant of the text around it, and keeps its own color.
        let format = |style: &crate::types::TokenStyle| {
          styled_format(&base_format, body_line_height, style, ui, bold_available, color, style_ref)
        };
        // The parser gives a link a token for each styled run. The handler sees each link once, at its first run,
        // with the text and the style of the whole link. When it takes the link over, the later runs add nothing.
        let runs = link_runs(tokens, token_index);
        let first_run = *runs.start() == token_index;
        let handled = first_run
          .then(|| {
            let whole_style = link_runs_style(tokens, runs.clone());
            let whole_base = format(&whole_style);
            let whole_font = whole_base.font_id.clone();
            let text = link_text(tokens, runs.clone());
            append_handler_link(ui, &mut job, &text, href, &whole_font, &whole_base, hyperlink_color, link_handler)
          })
          .flatten();
        if handled.is_some() {
          handled_link_through = Some(*runs.end());
        }
        let info = handled.unwrap_or_else(|| {
          // The handler gives the color of a link once, at its first run.
          if first_run {
            plain_link_color_of_runs = plain_link_color(href, hyperlink_color, link_handler);
          }
          let link_base = format(style);
          let link_font = link_base.font_id.clone();
          append_plain_link(&mut job, text, &link_font, &link_base, plain_link_color_of_runs)
        });
        if info.is_block_widget {
          segment_breaks.push(token_index);
        } else {
          for _ in 0..info.sections_added {
            section_to_token.push(token_index);
          }
          if let Some((start_char, end_char)) = info.inline_widget_span {
            inline_widget_spans.push((start_char, end_char, token_index, font_id.clone()));
          }
        }
      }
      Token::Image { .. } | Token::Table(_) => {
        segment_breaks.push(token_index);
      }
      Token::BlockquoteStart => {
        segment_breaks.push(token_index);
        blockquote_depth += 1;
      }
      Token::BlockquoteEnd => {
        segment_breaks.push(token_index);
        blockquote_depth = blockquote_depth.saturating_sub(1);
      }
      Token::HorizontalRule => {
        // A short transparent row that the rule is painted across. The parser puts the rule on a row
        // of its own, with a blank row above and below it, as between two paragraphs.
        let hr_char_pos = job.text.chars().count();
        push_section(&mut job, " ", 0.0, hr_format.clone());
        section_to_token.push(token_index);
        hr_positions.push(hr_char_pos);
      }
      Token::TaskListMarker { checked, .. } => {
        // The default egui fonts have no checkbox glyph, so the label paints the box over a transparent
        // placeholder. A copy of the text gives `[x]` or `[ ]`, so that the copy keeps the state of the box.
        let placeholder = if *checked { "[x]" } else { "[ ]" };
        let scale = font_id.size / TextStyle::Body.resolve(ui.style()).size;
        let side = ui.spacing().icon_width * scale;
        // The slot of the placeholder is as wide as the box, so the box covers the placeholder and the text of
        // each item starts at the same x. When the wider placeholder is wider than the box, as in a monospace
        // font, the placeholder gets a smaller font. Both placeholders get the same font. The row keeps the
        // body row height, because the format keeps its line height.
        let mut format = transparent_format.clone();
        let width = ui.ctx().fonts_mut(|f| {
          let mut width = |text: &str, font: &FontId| -> f32 { text.chars().map(|c| f.glyph_width(font, c)).sum() };
          let wider = width("[x]", &font_id).max(width("[ ]", &font_id));
          if wider > side {
            format.font_id.size *= side / wider;
          }
          width(placeholder, &format.font_id)
        });
        // The placeholder is in the center of the slot. The leading space of the next " " ends the slot.
        let margin = ((side - width) / 2.0).max(0.0);
        // The rows that the item wraps onto start at its text, after the slot and the " ". The marker holds the
        // first character of the item, so its wrap indent applies to the whole item.
        if token_index.checked_sub(1).is_some_and(|i| tokens[i].is_list_marker()) {
          let space = ui.ctx().fonts_mut(|f| f.glyph_width(&font_id, ' '));
          if let Some(marker) = marker_section.and_then(|index| job.sections.get_mut(index)) {
            marker.wrap_indent += 2.0 * margin + width + space;
          }
        }
        task_boxes.push((job.text.chars().count(), *checked, scale));
        push_section(&mut job, placeholder, margin, format);
        section_to_token.push(token_index);
        push_section(&mut job, " ", margin, base_format.clone());
        section_to_token.push(token_index);
      }
      Token::FootnoteRef { label } => {
        let mut format = TextFormat { color: hyperlink_color, valign: Align::TOP, ..base_format.clone() };
        format.font_id.size *= 0.75;
        let ref_text = label.to_string();
        push_section(&mut job, &ref_text, 0.0, format);
        section_to_token.push(token_index);
      }
      Token::FootnoteDef { label } => {
        let mut format = base_format.clone();
        apply_bold(&mut format, ui, bold_available);
        let def_text = format!("{label}. ");
        push_section(&mut job, &def_text, 0.0, format);
        section_to_token.push(token_index);
      }
    }
  }

  LayoutResult {
    job,
    section_to_token,
    code_block_spans,
    code_block_info,
    segment_breaks,
    hr_positions,
    task_boxes,
    inline_widget_spans,
  }
}

/// The code theme that a label gives to the layout functions.
///
/// With the `syntax_highlighting` feature it is `Option<&syntect::highlighting::Theme>`. Without it, it is
/// `Option<&()>`, and always `None`.
#[cfg(feature = "syntax_highlighting")]
pub type CodeThemeArg<'a> = Option<&'a syntect::highlighting::Theme>;

/// The code theme that a label gives to the layout functions. Without syntax highlighting, it is always `None`.
#[cfg(not(feature = "syntax_highlighting"))]
pub type CodeThemeArg<'a> = Option<&'a ()>;

/// `text` with one space at the start of each line, as a scrolling code block has. An empty `text` is one empty
/// line, so that an empty code block has the height of a block with one line.
pub(crate) fn pad_code_body(text: &str) -> String {
  if text.is_empty() {
    return " ".to_owned();
  }
  let mut padded = String::with_capacity(text.len() + text.lines().count());
  for (i, line) in text.lines().enumerate() {
    if i > 0 {
      padded.push('\n');
    }
    padded.push(' ');
    padded.push_str(line);
  }
  padded
}

#[cfg(feature = "syntax_highlighting")]
mod syntect_code {
  use std::sync::{Arc, LazyLock};

  use egui::epaint::text::Galley;
  use egui::{text::LayoutJob, Color32, FontFamily, FontId, Stroke, Ui};
  use syntect::easy::HighlightLines;
  use syntect::highlighting::{HighlightState, Highlighter, Style};
  use syntect::parsing::{ParseState, ScopeStack, SyntaxSet};

  use super::CodeThemeArg;

  /// The syntect syntaxes have no TypeScript and no JSX, so those languages use JavaScript.
  #[cfg(not(feature = "extra_syntaxes"))]
  fn effective_code_language(language: &str) -> &str {
    match language {
      "typescript" | "ts" | "tsx" => "javascript",
      "jsx" => "javascript",
      other => other,
    }
  }

  /// The `two-face` TypeScript and TSX syntaxes are the TypeScript grammar of VS Code. VS Code
  /// generates its JavaScript grammar from the TSX grammar, so JavaScript and JSX use TSX too. A
  /// VS Code theme then colors a code block as VS Code colors the same file.
  #[cfg(feature = "extra_syntaxes")]
  fn effective_code_language(language: &str) -> &str {
    match language {
      "javascript" | "js" | "jsx" => "tsx",
      other => other,
    }
  }

  #[cfg(not(feature = "extra_syntaxes"))]
  fn syntax_set() -> &'static SyntaxSet {
    static SYNTAX_SET: LazyLock<SyntaxSet> = LazyLock::new(|| {
      crate::probe::scope!("md::load_syntaxes");
      SyntaxSet::load_defaults_newlines()
    });
    &SYNTAX_SET
  }

  /// The syntaxes of `bat`, through `two-face`. They add TypeScript, TSX and many other languages
  /// to the syntect syntaxes.
  #[cfg(feature = "extra_syntaxes")]
  fn syntax_set() -> &'static SyntaxSet {
    static SYNTAX_SET: LazyLock<SyntaxSet> = LazyLock::new(|| {
      crate::probe::scope!("md::load_syntaxes");
      two_face::syntax::extra_newlines()
    });
    &SYNTAX_SET
  }

  fn theme_set() -> &'static syntect::highlighting::ThemeSet {
    static THEME_SET: LazyLock<syntect::highlighting::ThemeSet> = LazyLock::new(|| {
      crate::probe::scope!("md::load_themes");
      syntect::highlighting::ThemeSet::load_defaults()
    });
    &THEME_SET
  }

  fn resolve_syntect_theme<'a>(
    dark_mode: bool,
    code_theme: CodeThemeArg<'a>,
    installed: &'a Option<Arc<syntect::highlighting::Theme>>,
  ) -> &'a syntect::highlighting::Theme {
    if let Some(theme) = code_theme {
      return theme;
    }
    if let Some(theme) = installed.as_ref() {
      return theme.as_ref();
    }
    if dark_mode {
      &theme_set().themes["base16-ocean.dark"]
    } else {
      &theme_set().themes["base16-ocean.light"]
    }
  }

  pub(crate) fn theme_identity_ptr(ui: &Ui, code_theme: CodeThemeArg<'_>) -> usize {
    if let Some(theme) = code_theme {
      return theme as *const _ as usize;
    }
    if let Some(installed) = crate::theme::code_theme(ui.ctx(), ui.visuals().dark_mode) {
      return Arc::as_ptr(&installed) as usize;
    }
    0
  }

  /// The monospace font of a code block. `bold` is the `"mono-bold"` family when the app registers
  /// one; without it, a bold syntect style keeps the regular family.
  struct CodeFont {
    size: f32,
    bold: Option<FontFamily>,
  }

  impl CodeFont {
    fn new(ui: &Ui, size: f32) -> Self {
      Self { size, bold: super::registered_family(ui, "mono-bold") }
    }
  }

  fn append_highlight_ranges_at(
    job: &mut LayoutJob,
    ranges: &[(Style, &str)],
    mut byte_offset: usize,
    font: &CodeFont,
  ) {
    use egui::text::{ByteIndex, LayoutSection, TextFormat as TF};
    use syntect::highlighting::FontStyle;

    for (syn_style, range) in ranges {
      let byte_start = byte_offset;
      let byte_end = byte_offset + range.len();
      let fg = syn_style.foreground;
      let color = Color32::from_rgb(fg.r, fg.g, fg.b);
      let mut font_id = FontId::monospace(font.size);
      if let Some(bold) = font.bold.as_ref().filter(|_| syn_style.font_style.contains(FontStyle::BOLD)) {
        font_id.family = bold.clone();
      }
      let underline =
        if syn_style.font_style.contains(FontStyle::UNDERLINE) { Stroke::new(1.0, color) } else { Stroke::NONE };
      #[allow(clippy::useless_conversion)]
      job.sections.push(LayoutSection {
        leading_space: 0.0_f32.into(),
        wrap_indent: 0.0,
        byte_range: ByteIndex(byte_start)..ByteIndex(byte_end),
        format: TF {
          font_id,
          color,
          italics: syn_style.font_style.contains(FontStyle::ITALIC),
          underline,
          ..Default::default()
        },
      });
      byte_offset = byte_end;
    }
  }

  fn append_plain_padded_line(job: &mut LayoutJob, padded_line: &str, code_font_size: f32) {
    use egui::text::{ByteIndex, LayoutSection, TextFormat as TF};

    let byte_start = job.text.len();
    job.text.push_str(padded_line);
    #[allow(clippy::useless_conversion)]
    job.sections.push(LayoutSection {
      leading_space: 0.0_f32.into(),
      wrap_indent: 0.0,
      byte_range: ByteIndex(byte_start)..ByteIndex(job.text.len()),
      format: TF { font_id: FontId::monospace(code_font_size), ..Default::default() },
    });
  }

  fn highlight_padded_line_into(
    theme: &syntect::highlighting::Theme,
    parse_state: &ParseState,
    highlight_state: &HighlightState,
    ss: &SyntaxSet,
    job: &mut LayoutJob,
    padded_line: &str,
    font: &CodeFont,
  ) -> (ParseState, HighlightState) {
    #[cfg(test)]
    HIGHLIGHTED_LINES.set(HIGHLIGHTED_LINES.get() + 1);
    let mut h = HighlightLines::from_state(theme, highlight_state.clone(), parse_state.clone());
    match h.highlight_line(padded_line, ss) {
      Ok(ranges) => {
        let byte_offset = job.text.len();
        job.text.push_str(padded_line);
        append_highlight_ranges_at(job, &ranges, byte_offset, font);
        let (hs, ps) = h.state();
        (ps, hs)
      }
      Err(_) => {
        append_plain_padded_line(job, padded_line, font.size);
        (parse_state.clone(), highlight_state.clone())
      }
    }
  }

  #[cfg(test)]
  thread_local! {
    /// The number of lines that syntect highlighted on this thread.
    static HIGHLIGHTED_LINES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
  }

  fn pad_unpadded_line_with_ending(unpadded_line_with_opt_nl: &str) -> String {
    if let Some(content) = unpadded_line_with_opt_nl.strip_suffix('\n') {
      let mut s = String::with_capacity(content.len() + 2);
      s.push(' ');
      s.push_str(content);
      s.push('\n');
      s
    } else {
      let mut s = String::with_capacity(unpadded_line_with_opt_nl.len() + 1);
      s.push(' ');
      s.push_str(unpadded_line_with_opt_nl);
      s
    }
  }

  /// Lines with the constructs of most languages, so that a preload prepares the rules that a code block uses
  /// first: names, calls, numbers, strings, comments and blocks.
  const PRELOAD_SAMPLE: &str = " fn main(n: u64) -> u64 {\n     let s = \"text\"; // comment\n     match n { 0 | 1 => 'c', _ => 2.5 }\n     /* block */ x = [1, 2] # comment\n }\n";

  /// Load the syntaxes and the themes of syntect, and prepare the syntax of each language in `languages`, such as
  /// `"rust"` or `"python"`.
  ///
  /// syntect prepares the syntax of a language the first time that it highlights the language, and that takes about
  /// 10 ms. A label that shows the first code block in a language then takes one long frame. Call this function
  /// once at the start of the app, on a thread other than the UI thread, with the languages that the app expects.
  /// Each step happens once in a process. A label that needs a syntax while this function prepares it waits for it.
  /// A language that syntect does not know is ignored.
  pub fn preload_code_languages(languages: &[&str]) {
    crate::probe::scope!("md::preload_code_languages");
    let ss = syntax_set();
    let theme = &theme_set().themes["base16-ocean.dark"];
    for language in languages {
      if let Some(syntax) = ss.find_syntax_by_token(effective_code_language(language)) {
        let mut lines = HighlightLines::new(syntax, theme);
        for line in PRELOAD_SAMPLE.lines() {
          let _ = lines.highlight_line(line, ss);
        }
      }
    }
  }

  /// The highlighted job of a code block in a galley, kept so that the next layout of the block, or of the block
  /// with more lines, highlights only its new lines.
  #[derive(Clone)]
  struct InlineCodeEntry {
    identity_hash: u64,
    source: Arc<str>,
    /// The byte length of the lines at the start of `source` that `frozen_job` holds. The padded body ends its
    /// last line without a newline, so a line is frozen only when a line comes after it.
    frozen_len: usize,
    /// The syntect state after the frozen lines. `None` for a language that syntect does not know, whose entry
    /// serves the same source only.
    states: Option<(ParseState, HighlightState)>,
    frozen_job: Arc<LayoutJob>,
    job: Arc<LayoutJob>,
    /// `Context::cumulative_pass_nr` of the last pass that used the entry.
    used_in_pass: u64,
  }

  /// The code blocks that the labels of a context highlighted last, the newest at the end.
  #[derive(Clone, Default)]
  struct InlineCodeCache {
    entries: Vec<InlineCodeEntry>,
    /// The last pass that used the cache, and the pass before it that used it.
    passes: (u64, u64),
  }

  /// The number of code blocks that an [`InlineCodeCache`] keeps in addition to the blocks of its last two passes.
  ///
  /// A layout reads the blocks of a document in order. A cache that dropped its oldest entry at a fixed length would
  /// drop each block just before the next layout reads it, once a document has more blocks than that length. So the
  /// cache keeps every entry of the last pass that used it, also when that pass was long ago, as before a pause in a
  /// stream, and of the pass that uses it now. It drops the oldest of the others.
  const INLINE_CODE_CACHE_LEN: usize = 32;

  /// The line of `pad_code_body` for the source line `line`, without its line ending, as `str::lines` gives it.
  fn padded_line(line: &str, newline: bool) -> String {
    let mut padded = String::with_capacity(line.len() + 2);
    padded.push(' ');
    padded.push_str(line);
    if newline {
      padded.push('\n');
    }
    padded
  }

  /// The highlighted job of the code `text`, which is `highlight_code` of `padded`, the `pad_code_body` of
  /// `text`. The labels of a context share the jobs of their last code blocks. The whole-document path lays out
  /// the document again on each frame of a stream, so a block that does not change costs no highlight, and a
  /// block that grows highlights its new lines only.
  pub(crate) fn inline_code_job(
    ui: &Ui,
    text: &str,
    padded: &str,
    language: &str,
    code_font_size: f32,
    code_theme: CodeThemeArg<'_>,
  ) -> LayoutJob {
    use std::hash::{Hash, Hasher};
    crate::probe::scope!("md::highlight");

    let font = CodeFont::new(ui, code_font_size);
    let dark_mode = ui.visuals().dark_mode;
    let identity_hash = {
      let mut hasher = std::collections::hash_map::DefaultHasher::new();
      language.hash(&mut hasher);
      code_font_size.to_bits().hash(&mut hasher);
      font.bold.hash(&mut hasher);
      dark_mode.hash(&mut hasher);
      theme_identity_ptr(ui, code_theme).hash(&mut hasher);
      hasher.finish()
    };
    let cache_id = egui::Id::unique("egui_markdown_inline_code");
    let mut cache = ui.data_mut(|d| std::mem::take(d.get_temp_mut_or_default::<InlineCodeCache>(cache_id)));

    // The entry of the same source, else the entry with the longest frozen start of `text`. An entry with no
    // frozen line saves no highlight, so it serves its own source only.
    let found =
      cache.entries.iter().rposition(|e| e.identity_hash == identity_hash && e.source.as_ref() == text).or_else(|| {
        let extends = |e: &InlineCodeEntry| {
          e.identity_hash == identity_hash
            && e.states.is_some()
            && e.frozen_len > 0
            && text.len() > e.frozen_len
            && text.as_bytes()[..e.frozen_len] == e.source.as_bytes()[..e.frozen_len]
        };
        cache.entries.iter().enumerate().filter(|(_, e)| extends(e)).max_by_key(|(_, e)| e.frozen_len).map(|(i, _)| i)
      });
    let previous = found.map(|i| cache.entries.remove(i));

    let entry = match previous {
      Some(entry) if entry.source.as_ref() == text => entry,
      previous => {
        let ss = syntax_set();
        let installed = crate::theme::code_theme(ui.ctx(), dark_mode);
        let syn_theme = resolve_syntect_theme(dark_mode, code_theme, &installed);
        match ss.find_syntax_by_token(effective_code_language(language)) {
          Some(syntax) => extend_inline_code(previous, text, identity_hash, syntax, syn_theme, ss, &font),
          None => {
            let job = Arc::new(highlight_code(ui, padded, language, code_font_size, code_theme));
            InlineCodeEntry {
              identity_hash,
              source: Arc::from(text),
              frozen_len: 0,
              states: None,
              frozen_job: Arc::default(),
              job,
              used_in_pass: 0,
            }
          }
        }
      }
    };
    let job = (*entry.job).clone();
    let pass = ui.ctx().cumulative_pass_nr();
    if cache.passes.0 != pass {
      cache.passes = (pass, cache.passes.0);
    }
    cache.entries.push(InlineCodeEntry { used_in_pass: pass, ..entry });
    let kept = |e: &InlineCodeEntry| e.used_in_pass == cache.passes.0 || e.used_in_pass == cache.passes.1;
    let mut others = cache.entries.iter().filter(|e| !kept(e)).count();
    let mut entries = std::mem::take(&mut cache.entries);
    entries.retain(|e| {
      let drop = others > INLINE_CODE_CACHE_LEN && !kept(e);
      others -= usize::from(drop);
      !drop
    });
    cache.entries = entries;
    ui.data_mut(|d| d.insert_temp(cache_id, cache));
    job
  }

  /// The entry of `text`, from the frozen lines of `previous` when it has them, with each new line highlighted.
  fn extend_inline_code(
    previous: Option<InlineCodeEntry>,
    text: &str,
    identity_hash: u64,
    syntax: &syntect::parsing::SyntaxReference,
    syn_theme: &syntect::highlighting::Theme,
    ss: &SyntaxSet,
    font: &CodeFont,
  ) -> InlineCodeEntry {
    let (mut frozen_len, (mut parse_state, mut highlight_state), mut frozen_job) = match previous {
      Some(InlineCodeEntry { frozen_len, states: Some(states), frozen_job, .. }) => {
        (frozen_len, states, Arc::unwrap_or_clone(frozen_job))
      }
      _ => {
        let highlighter = Highlighter::new(syn_theme);
        let states = (ParseState::new(syntax), HighlightState::new(&highlighter, ScopeStack::new()));
        (0, states, LayoutJob { text: String::new(), ..Default::default() })
      }
    };
    // Freeze each line that a line comes after, as `str::lines` splits the text.
    while let Some(newline) = text[frozen_len..].find('\n').map(|i| frozen_len + i) {
      if newline + 1 == text.len() {
        break;
      }
      let line = &text[frozen_len..newline];
      let line = line.strip_suffix('\r').unwrap_or(line);
      (parse_state, highlight_state) = highlight_padded_line_into(
        syn_theme,
        &parse_state,
        &highlight_state,
        ss,
        &mut frozen_job,
        &padded_line(line, true),
        font,
      );
      frozen_len = newline + 1;
    }
    // The last line, without its line ending. An empty block is one empty line, as `pad_code_body` makes it.
    let tail = &text[frozen_len..];
    let tail = tail.strip_suffix('\n').map_or(tail, |line| line.strip_suffix('\r').unwrap_or(line));
    let mut job = frozen_job.clone();
    let _ = highlight_padded_line_into(
      syn_theme,
      &parse_state,
      &highlight_state,
      ss,
      &mut job,
      &padded_line(tail, false),
      font,
    );
    InlineCodeEntry {
      identity_hash,
      source: Arc::from(text),
      frozen_len,
      states: Some((parse_state, highlight_state)),
      frozen_job: Arc::new(frozen_job),
      job: Arc::new(job),
      used_in_pass: 0,
    }
  }

  /// The cache of a scrolling code block. It keeps the syntect state after the last complete line, so that
  /// a code block that grows highlights only its new lines.
  #[derive(Clone)]
  pub(crate) struct StreamingCodeCache {
    pub identity_hash: u64,
    pub source: Arc<str>,
    /// The byte length of the complete lines at the start of `source`, which the states and `frozen_job` hold.
    pub frozen_len: usize,
    pub parse_state: ParseState,
    pub highlight_state: HighlightState,
    pub frozen_job: Arc<LayoutJob>,
    pub galley: Arc<Galley>,
  }

  /// The [`LayoutJob`] of the code `body`, highlighted for `language`.
  ///
  /// The theme is `code_theme`, else the theme that [`crate::set_code_themes`] installed, else the
  /// built-in `base16-ocean` theme for the current dark mode.
  pub fn highlight_code(
    ui: &Ui,
    body: &str,
    language: &str,
    code_font_size: f32,
    code_theme: CodeThemeArg<'_>,
  ) -> LayoutJob {
    use egui_extras::syntax_highlighting;

    let ss = syntax_set();
    let style = ui.style();
    let installed = crate::theme::code_theme(ui.ctx(), style.visuals.dark_mode);
    let syn_theme = resolve_syntect_theme(style.visuals.dark_mode, code_theme, &installed);

    if let Some(syntax) = ss.find_syntax_by_token(effective_code_language(language)) {
      let highlighter = Highlighter::new(syn_theme);
      let mut parse_state = ParseState::new(syntax);
      let mut highlight_state = HighlightState::new(&highlighter, ScopeStack::new());
      let mut job = LayoutJob { text: String::new(), ..Default::default() };
      let font = CodeFont::new(ui, code_font_size);
      for line in syntect::util::LinesWithEndings::from(body) {
        let (ps, hs) = highlight_padded_line_into(syn_theme, &parse_state, &highlight_state, ss, &mut job, line, &font);
        parse_state = ps;
        highlight_state = hs;
      }
      return job;
    }

    let theme = syntax_highlighting::CodeTheme::from_style(style);
    let mut layout_job = syntax_highlighting::highlight(ui.ctx(), style, &theme, body, language);
    for section in &mut layout_job.sections {
      section.format.font_id = FontId::monospace(code_font_size);
    }
    layout_job
  }

  /// The cache of a scrolling code block for the source `text`, from `cached` when it is still valid.
  pub(crate) fn scrolling_code_galley(
    ui: &mut Ui,
    text: &str,
    language: &str,
    code_font_size: f32,
    identity_hash: u64,
    code_theme: CodeThemeArg<'_>,
    cached: Option<StreamingCodeCache>,
  ) -> StreamingCodeCache {
    if let Some(cached) = &cached {
      if cached.identity_hash == identity_hash && cached.source.as_ref() == text {
        return cached.clone();
      }
    }

    let ss = syntax_set();
    let dark_mode = ui.visuals().dark_mode;
    let installed = crate::theme::code_theme(ui.ctx(), dark_mode);
    let syn_theme = resolve_syntect_theme(dark_mode, code_theme, &installed);

    let Some(syntax) = ss.find_syntax_by_token(effective_code_language(language)) else {
      return rebuild_unknown_language(ui, text, language, code_font_size, identity_hash, code_theme, syn_theme);
    };

    if let Some(mut cached) = cached.filter(|c| {
      c.identity_hash == identity_hash
        && text.len() >= c.frozen_len
        && text.as_bytes()[..c.frozen_len] == c.source.as_bytes()[..c.frozen_len]
    }) {
      let font = CodeFont::new(ui, code_font_size);
      let rest = &text[cached.frozen_len..];
      let mut consumed = 0usize;
      let mut frozen_job = Arc::unwrap_or_clone(cached.frozen_job);
      while let Some(rel_nl) = rest[consumed..].find('\n') {
        let end = consumed + rel_nl + 1;
        let padded_line = pad_unpadded_line_with_ending(&rest[consumed..end]);
        let (ps, hs) = highlight_padded_line_into(
          syn_theme,
          &cached.parse_state,
          &cached.highlight_state,
          ss,
          &mut frozen_job,
          &padded_line,
          &font,
        );
        cached.parse_state = ps;
        cached.highlight_state = hs;
        consumed = end;
      }
      cached.frozen_len += consumed;
      cached.frozen_job = Arc::new(frozen_job);

      let mut paint_job = (*cached.frozen_job).clone();
      let incomplete = &text[cached.frozen_len..];
      // An empty block is one empty line, as `pad_code_body` makes it.
      if !incomplete.is_empty() || text.is_empty() {
        let padded_tail = pad_unpadded_line_with_ending(incomplete);
        let _ = highlight_padded_line_into(
          syn_theme,
          &cached.parse_state,
          &cached.highlight_state,
          ss,
          &mut paint_job,
          &padded_tail,
          &font,
        );
      }
      paint_job.wrap.max_width = f32::INFINITY;
      cached.galley = ui.fonts_mut(|f| f.layout_job(paint_job));
      cached.source = Arc::from(text);
      return cached;
    }

    rebuild_streaming(ui, text, code_font_size, identity_hash, syn_theme, syntax, ss)
  }

  fn rebuild_unknown_language(
    ui: &mut Ui,
    text: &str,
    language: &str,
    code_font_size: f32,
    identity_hash: u64,
    code_theme: CodeThemeArg<'_>,
    syn_theme: &syntect::highlighting::Theme,
  ) -> StreamingCodeCache {
    let padded = super::pad_code_body(text);
    let mut job = highlight_code(ui, &padded, language, code_font_size, code_theme);
    job.wrap.max_width = f32::INFINITY;
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let highlighter = Highlighter::new(syn_theme);
    StreamingCodeCache {
      identity_hash,
      source: Arc::from(text),
      frozen_len: text.len(),
      parse_state: ParseState::new(syntax_set().find_syntax_plain_text()),
      highlight_state: HighlightState::new(&highlighter, ScopeStack::new()),
      frozen_job: Arc::new(LayoutJob::default()),
      galley,
    }
  }

  fn rebuild_streaming(
    ui: &mut Ui,
    text: &str,
    code_font_size: f32,
    identity_hash: u64,
    syn_theme: &syntect::highlighting::Theme,
    syntax: &syntect::parsing::SyntaxReference,
    ss: &SyntaxSet,
  ) -> StreamingCodeCache {
    let highlighter = Highlighter::new(syn_theme);
    let font = CodeFont::new(ui, code_font_size);
    let mut parse_state = ParseState::new(syntax);
    let mut highlight_state = HighlightState::new(&highlighter, ScopeStack::new());
    let mut frozen_job = LayoutJob { text: String::new(), ..Default::default() };
    let mut frozen_len = 0usize;
    let mut incomplete = "";

    for line in syntect::util::LinesWithEndings::from(text) {
      if line.ends_with('\n') {
        let padded_line = pad_unpadded_line_with_ending(line);
        let (ps, hs) = highlight_padded_line_into(
          syn_theme,
          &parse_state,
          &highlight_state,
          ss,
          &mut frozen_job,
          &padded_line,
          &font,
        );
        parse_state = ps;
        highlight_state = hs;
        frozen_len += line.len();
      } else {
        incomplete = line;
      }
    }

    let mut paint_job = frozen_job.clone();
    // An empty block is one empty line, as `pad_code_body` makes it.
    if !incomplete.is_empty() || text.is_empty() {
      let padded_tail = pad_unpadded_line_with_ending(incomplete);
      let _ =
        highlight_padded_line_into(syn_theme, &parse_state, &highlight_state, ss, &mut paint_job, &padded_tail, &font);
    }
    paint_job.wrap.max_width = f32::INFINITY;
    let galley = ui.fonts_mut(|f| f.layout_job(paint_job));

    StreamingCodeCache {
      identity_hash,
      source: Arc::from(text),
      frozen_len,
      parse_state,
      highlight_state,
      frozen_job: Arc::new(frozen_job),
      galley,
    }
  }

  #[cfg(test)]
  mod tests {
    use super::*;
    use egui::epaint::text::ByteRangeExt as _;
    use egui::{vec2, Context, RawInput, Rect, UiBuilder};
    use std::fmt::Write as _;

    /// The number of lines that syntect highlights in a layout of `markdown` on the whole-document path.
    fn lines_highlighted_by_layout(ctx: &Context, markdown: &str) -> usize {
      let tokens = crate::parse(markdown).tokens;
      let mut lines = 0;
      let mut output = ctx.run_ui(RawInput::default(), |ui| {
        HIGHLIGHTED_LINES.set(0);
        let style = crate::MarkdownStyle::default();
        let font = FontId::proportional(14.0);
        let _ = crate::layout::build_layout(
          ui,
          &tokens,
          font,
          Color32::WHITE,
          None,
          f32::INFINITY,
          false,
          None,
          false,
          &style,
          None,
        );
        lines = HIGHLIGHTED_LINES.get();
      });
      output.textures_delta.clear();
      lines
    }

    /// The whole-document path lays out the document again on each frame of a stream. A code block that grows by
    /// a line then highlights only its new line and the line before it, and a code block that does not change
    /// highlights no line.
    #[test]
    fn a_growing_code_block_highlights_only_its_new_lines() {
      let ctx = Context::default();
      let body = growing_body(200);
      let before = format!("Intro.\n\n```rust\nfn a() {{}}\n```\n\nMore.\n\n```rust\n{body}```\n");
      lines_highlighted_by_layout(&ctx, &before);
      let grown = format!("{}    log.insert(seq)\n```\n", before.strip_suffix("```\n").unwrap());
      let lines = lines_highlighted_by_layout(&ctx, &grown);
      assert!(lines <= 2, "a layout after one new line highlighted {lines} lines");
    }

    /// A document with more code blocks than the cache keeps beside the blocks of a pass highlights each block once.
    /// A layout reads the blocks in order, so a cache that dropped its oldest entry would drop each block just
    /// before the next layout reads it.
    #[test]
    fn more_code_blocks_than_the_cache_keeps_highlight_once() {
      let blocks = INLINE_CODE_CACHE_LEN + 8;
      let mut markdown = String::new();
      for b in 0..blocks {
        let _ = write!(markdown, "Para {b}.\n\n```rust\nfn f{b}() {{\n    let x = {b};\n}}\n```\n\n");
      }
      let ctx = Context::default();
      let lines: Vec<usize> = (0..3).map(|_| lines_highlighted_by_layout(&ctx, &markdown)).collect();
      assert_eq!(lines, [blocks * 3, 0, 0], "the lines that each layout highlighted");
    }

    /// A preload prepares syntaxes and changes no highlight. It ignores a language that syntect does not know.
    #[test]
    fn a_preload_changes_no_highlight() {
      let ctx = Context::default();
      let mut output = ctx.run_ui(RawInput::default(), |ui| {
        let code = " fn main() {\n     let s = \"text\"; // comment\n }";
        let before = highlight_code(ui, code, "python", 14.0, None);
        preload_code_languages(&["python", "no-such-language"]);
        assert_eq!(highlight_code(ui, code, "python", 14.0, None), before);
      });
      output.textures_delta.clear();
    }

    /// The cached job of each prefix of a code block, streamed a byte at a time, is the job of a highlight of the
    /// whole prefix. The code has a comment over several lines, a string, blank lines and `\r\n` line endings.
    #[test]
    fn the_cached_job_of_a_streamed_code_block_matches_a_full_highlight() {
      let code = "/* a comment\r\n over lines */\nfn main() {\n\n    let s = \"text\";\r\n}\n\n";
      let ctx = Context::default();
      let mut output = ctx.run_ui(RawInput::default(), |ui| {
        for language in ["rust", "no-such-language"] {
          for end in (0..=code.len()).filter(|&end| code.is_char_boundary(end)) {
            let text = &code[..end];
            let padded = crate::layout::pad_code_body(text);
            let cached = inline_code_job(ui, text, &padded, language, 14.0, None);
            assert_eq!(cached, highlight_code(ui, &padded, language, 14.0, None), "{language} {text:?}");
          }
        }
      });
      output.textures_delta.clear();
    }

    fn growing_body(n: usize) -> String {
      let mut body = String::from("fn claim(log: &Log, seq: u64) -> Result<(), ClaimError> {\n");
      for idx in 0..n {
        let _ = writeln!(body, "    let step_{idx} = log.tail()?;");
      }
      body
    }

    #[test]
    fn frozen_len_advances_on_complete_lines() {
      let ctx = Context::default();
      let screen = Rect::from_min_size(egui::pos2(0.0, 0.0), vec2(700.0, 400.0));
      let mut output = ctx.run_ui(RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
        let mut child = ui.new_child(UiBuilder::new().max_rect(screen));
        let c1 = scrolling_code_galley(&mut child, "fn main() {\n    let x", "rust", 12.0, 1, None, None);
        assert_eq!(c1.frozen_len, "fn main() {\n".len());
        assert!(c1.source.as_ref().ends_with("let x"));

        let c2 =
          scrolling_code_galley(&mut child, "fn main() {\n    let x = 1;\n    let y", "rust", 12.0, 1, None, Some(c1));
        assert_eq!(c2.frozen_len, "fn main() {\n    let x = 1;\n".len());
        assert_eq!(c2.source.as_ref(), "fn main() {\n    let x = 1;\n    let y");
      });
      output.textures_delta.clear();
    }

    #[test]
    fn append_reuses_frozen_prefix_bytes() {
      let ctx = Context::default();
      let screen = Rect::from_min_size(egui::pos2(0.0, 0.0), vec2(700.0, 400.0));
      let mut output = ctx.run_ui(RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
        let mut child = ui.new_child(UiBuilder::new().max_rect(screen));
        let a = growing_body(20);
        let c1 = scrolling_code_galley(&mut child, &a, "rust", 12.0, 1, None, None);
        assert_eq!(c1.frozen_len, a.len());

        let b = growing_body(21);
        assert!(b.starts_with(&a));
        let frozen_before = c1.frozen_len;
        let c2 = scrolling_code_galley(&mut child, &b, "rust", 12.0, 1, None, Some(c1));
        assert!(c2.frozen_len > frozen_before);
        assert_eq!(c2.frozen_len, b.len());
        assert_eq!(c2.source.as_ref(), b);
      });
      output.textures_delta.clear();
    }

    /// A code block shows the italic and the bold that the syntect theme gives a scope. Bold uses
    /// the `"mono-bold"` family that the app registers.
    #[test]
    fn code_takes_the_font_style_of_the_theme() {
      use syntect::highlighting::{FontStyle, ScopeSelectors, StyleModifier, Theme, ThemeItem};

      let item = |scope: &str, font_style| ThemeItem {
        scope: scope.parse::<ScopeSelectors>().unwrap(),
        style: StyleModifier { foreground: None, background: None, font_style: Some(font_style) },
      };
      let theme = Theme {
        scopes: vec![item("string", FontStyle::ITALIC), item("entity.name.function", FontStyle::BOLD)],
        ..Default::default()
      };

      let ctx = Context::default();
      let mut fonts = egui::FontDefinitions::default();
      let mono = fonts.families[&FontFamily::Monospace].clone();
      fonts.families.insert(FontFamily::Name("mono-bold".into()), mono);
      ctx.set_fonts(fonts);
      let mut output = ctx.run_ui(RawInput::default(), |ui| {
        let job = highlight_code(ui, "fn main() { \"text\" }\n", "rust", 12.0, Some(&theme));
        let format_of = |needle: &str| {
          let section = job.sections.iter().find(|s| job.text[s.byte_range.as_usize()].contains(needle)).unwrap();
          section.format.clone()
        };
        assert!(format_of("text").italics);
        assert_eq!(format_of("text").font_id.family, FontFamily::Monospace);
        assert!(!format_of("main").italics);
        assert_eq!(format_of("main").font_id.family, FontFamily::Name("mono-bold".into()));
      });
      output.textures_delta.clear();
    }
  }
}
#[cfg(feature = "syntax_highlighting")]
pub use syntect_code::preload_code_languages;
#[cfg(feature = "syntax_highlighting")]
pub(crate) use syntect_code::{inline_code_job, scrolling_code_galley, theme_identity_ptr, StreamingCodeCache};

/// The highlighted job of the code `text`, whose `pad_code_body` is `padded`.
#[cfg(not(feature = "syntax_highlighting"))]
fn inline_code_job(
  ui: &Ui,
  _text: &str,
  padded: &str,
  language: &str,
  code_font_size: f32,
  code_theme: CodeThemeArg<'_>,
) -> LayoutJob {
  highlight_code(ui, padded, language, code_font_size, code_theme)
}

/// The [`LayoutJob`] of the code `body`, highlighted for `language` by the small built-in highlighter of
/// `egui_extras`, because the crate has no `syntect`.
#[cfg(not(feature = "syntax_highlighting"))]
pub fn highlight_code(
  ui: &Ui,
  body: &str,
  language: &str,
  code_font_size: f32,
  _code_theme: CodeThemeArg<'_>,
) -> LayoutJob {
  use egui_extras::syntax_highlighting;

  let style = ui.style();
  let mut job = syntax_highlighting::highlight(ui.ctx(), style, &plain_code_theme(style), body, language);
  // `egui_extras` returns one section in a fixed gray when it does not know the language. A known language
  // gives two or more sections, because `pad_code_body` starts each line with a space, and the highlighter
  // makes a separate token of the space. This code gives the one section the code color of the visuals.
  let plain = job.sections.len() == 1;
  for section in &mut job.sections {
    section.format.font_id = FontId::monospace(code_font_size);
    if plain {
      section.format.color = plain_code_color(ui.visuals());
    }
  }
  job
}

/// The color of the code in [`highlight_code`] for a language that `egui_extras` does not know.
#[cfg(not(feature = "syntax_highlighting"))]
pub(crate) fn plain_code_color(visuals: &egui::Visuals) -> Color32 {
  visuals.code.text_color.unwrap_or_else(|| visuals.text_color())
}

/// The theme of the code in [`highlight_code`] without `syntect`.
#[cfg(not(feature = "syntax_highlighting"))]
pub(crate) fn plain_code_theme(style: &egui::Style) -> egui_extras::syntax_highlighting::CodeTheme {
  egui_extras::syntax_highlighting::CodeTheme::from_style(style)
}

#[cfg(test)]
mod section_tests {
  use super::*;

  /// A document with each example document, task lists, rules and rows that end in inline code.
  fn long_document() -> String {
    let mut doc = String::new();
    for text in [
      include_str!("../examples/markdown/showcase.md"),
      include_str!("../examples/markdown/features.md"),
      include_str!("../examples/markdown/code_blocks.md"),
      include_str!("../examples/markdown/streaming.md"),
      include_str!("../examples/markdown/readme.md"),
      include_str!("../tests/fixtures/old_advanced.md"),
    ] {
      doc.push_str(text);
      doc.push_str("\n\n- [x] done\n- [ ] open\n\n---\n\n");
    }
    for i in 0..60 {
      let _ = std::fmt::Write::write_fmt(
        &mut doc,
        format_args!("Line {i} ends in `code {i}`  \nnext line with *em* `c`\n\n"),
      );
    }
    doc
  }

  /// The difference between the galley that [`shape`] gives for `job` and the galley of the whole job, if any.
  fn shape_differs(ui: &Ui, job: LayoutJob) -> Option<String> {
    let whole = ui.fonts_mut(|f| f.layout_job(job.clone()));
    let parts = shape(ui, job);
    if parts.rows.len() != whole.rows.len() {
      return Some(format!("{} rows, not {}", parts.rows.len(), whole.rows.len()));
    }
    for (i, (a, b)) in parts.rows.iter().zip(&whole.rows).enumerate() {
      if (a.pos, a.size, a.ends_with_newline) != (b.pos, b.size, b.ends_with_newline) {
        return Some(format!("row {i}: {:?} {:?}, not {:?} {:?}", a.pos, a.size, b.pos, b.size));
      }
      let glyphs = |row: &egui::epaint::text::PlacedRow| -> Vec<(char, egui::Pos2, f32)> {
        row.glyphs.iter().map(|g| (g.chr, g.pos, g.line_height)).collect()
      };
      if glyphs(a) != glyphs(b) {
        return Some(format!("the glyphs of row {i}"));
      }
    }
    // At a fractional scale, egui rounds the bottom of the rect from a row height that it rounds after, and that
    // the parts no longer hold. So the bottom can differ by one step of the grid of `GuiRounding`, 1/32 point.
    let tolerance = if ui.ctx().pixels_per_point().fract() == 0.0 { 0.0 } else { 1.0 / 32.0 };
    let off =
      (parts.rect.min - whole.rect.min).abs().max_elem().max((parts.rect.max - whole.rect.max).abs().max_elem());
    if off > tolerance + 1e-4 {
      return Some(format!(
        "the rect {:.5?} {:.5?}, not {:.5?} {:.5?}",
        parts.rect.min, parts.rect.max, whole.rect.min, whole.rect.max
      ));
    }
    if parts.mesh_bounds != whole.mesh_bounds {
      return Some(format!("the mesh bounds {:?}, not {:?}", parts.mesh_bounds, whole.mesh_bounds));
    }
    (parts.text() != whole.text()).then(|| "the text".to_owned())
  }

  /// [`shape`] splits a long job in parts. The galley of the parts has the rows, the glyphs, the rect and the mesh
  /// bounds of the galley of the whole job, at each scale, at each width and at each prefix of the text, as a stream
  /// shows it. A fractional scale or width rounds the x of a row and the rect. At a fractional scale the bottom of
  /// the rect can differ by 1/32 point, and at a whole scale it is the same.
  #[test]
  fn a_job_shaped_in_parts_matches_the_whole_job() {
    let doc = long_document();
    let mut failures = Vec::new();
    let mut split = 0;
    for pixels_per_point in [1.0, 1.25, 1.5, 1.75, 2.0, 0.8] {
      let ctx = egui::Context::default();
      ctx.set_pixels_per_point(pixels_per_point);
      let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        let style = MarkdownStyle::default();
        let font = FontId::proportional(14.0);
        let color = ui.visuals().text_color();
        for end in [doc.len() / 3, doc.len() / 2 + 7, doc.len()] {
          let end = (0..=end).rev().find(|&i| doc.is_char_boundary(i)).unwrap();
          let markdown = crate::parse(&doc[..end]);
          for width in [f32::INFINITY, 300.0, 173.3, 90.0] {
            let mut job =
              build_layout(ui, &markdown.tokens, font.clone(), color, None, width, false, None, false, &style, None)
                .job;
            job.wrap.max_width = width;
            split += usize::from(part_ends(&job).len() > 1);
            if let Some(failure) = shape_differs(ui, job) {
              failures.push(format!("scale {pixels_per_point}, {end} bytes, width {width}: {failure}"));
            }
          }
        }
      });
      output.textures_delta.clear();
    }
    assert!(split >= 60, "the test needs jobs that shape splits, and {split} were split");
    assert!(failures.is_empty(), "{} failures, the first: {:#?}", failures.len(), &failures[..failures.len().min(5)]);
  }

  /// egui adds the right margin of the background of a section to the row after it. [`shape`] does not split after
  /// such a section, as a `map_job` that marks each row in a color with a margin makes.
  #[test]
  fn a_job_with_background_margins_shaped_in_parts_matches_the_whole_job() {
    let doc = long_document();
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
      let style = MarkdownStyle::default();
      let font = FontId::proportional(14.0);
      let color = ui.visuals().text_color();
      let markdown = crate::parse(&doc);
      for width in [f32::INFINITY, 300.0] {
        let mut job =
          build_layout(ui, &markdown.tokens, font.clone(), color, None, width, false, None, false, &style, None).job;
        job.wrap.max_width = width;
        for section in &mut job.sections {
          if job.text[section.byte_range.as_usize()].ends_with('\n') {
            section.format.background = Color32::YELLOW;
            section.format.background_margin = egui::Margin::symmetric(4, 0);
          }
        }
        assert_eq!(shape_differs(ui, job), None, "width {width}");
      }
    });
    output.textures_delta.clear();
  }

  /// A long job that does not change gets the galley of the last pass, and a job that grows after a pause reuses the
  /// parts before its end, also when egui dropped their galleys from its own cache.
  #[test]
  fn a_long_job_that_does_not_change_keeps_its_galley() {
    let doc = long_document();
    let ctx = egui::Context::default();
    let galley_of = |text: &str| {
      let mut galley = None;
      let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        let markdown = crate::parse(text);
        let style = MarkdownStyle::default();
        let color = ui.visuals().text_color();
        let mut job = build_layout(
          ui,
          &markdown.tokens,
          FontId::proportional(14.0),
          color,
          None,
          300.0,
          false,
          None,
          false,
          &style,
          None,
        )
        .job;
        job.wrap.max_width = 300.0;
        galley = Some(shape(ui, job));
      });
      output.textures_delta.clear();
      galley.unwrap()
    };
    let first = galley_of(&doc);
    for _ in 0..3 {
      assert!(Arc::ptr_eq(&first, &galley_of(&doc)), "a pass with the same job shaped it again");
    }
    let grown = galley_of(&format!("{doc}More text."));
    let shared = grown.rows.iter().zip(&first.rows).filter(|(a, b)| Arc::ptr_eq(&a.row, &b.row)).count();
    assert!(shared * 10 >= first.rows.len() * 9, "{shared} of {} rows are the rows before the pause", first.rows.len());
  }

  /// Without `syntect`, a code block in a language that `egui_extras` knows still has colors.
  #[cfg(not(feature = "syntax_highlighting"))]
  #[test]
  fn code_is_highlighted_without_syntect() {
    egui::__run_test_ui(|ui| {
      let color_count = |language: &str| {
        let job = highlight_code(ui, "fn main() { let x = 42; }", language, 14.0, None);
        let mut colors: Vec<_> = job.sections.iter().map(|s| s.format.color).collect();
        colors.dedup();
        colors.len()
      };
      assert!(1 < color_count("rs"));
      assert_eq!(color_count("not-a-language"), 1);
    });
  }

  /// Code and links inside a heading have the size of the heading.
  #[test]
  fn code_and_links_in_a_heading_have_the_heading_size() {
    let markdown = crate::parse("# Title `code` [link](u)");
    let mut checked = false;
    egui::__run_test_ui(|ui| {
      let style = MarkdownStyle::default();
      let font = FontId::proportional(14.0);
      let color = ui.visuals().text_color();
      let layout =
        build_layout(ui, &markdown.tokens, font, color, None, f32::INFINITY, false, None, false, &style, None);
      let size_of = |text: &str| {
        let section = layout.job.sections.iter().find(|s| &layout.job.text[s.byte_range.as_usize()] == text).unwrap();
        section.format.font_id.size
      };
      let heading = 14.0 * style.heading.scales[0];
      assert_eq!(size_of("Title "), heading);
      assert_eq!(size_of("code"), heading);
      assert_eq!(size_of("link"), heading);
      checked = true;
    });
    assert!(checked);
  }

  /// Inline code uses the monospace family, as a code block does, and keeps the size of the text
  /// around it. Bold inline code uses the `"mono-bold"` family when the app registers it, also when the
  /// app does not register `"bold"`.
  #[test]
  fn inline_code_is_monospace() {
    let markdown = crate::parse("Plain `code`, **bold `strong`**.\n\n# Title `heading`");
    for register_bold in [true, false] {
      let ctx = egui::Context::default();
      let mut fonts = egui::FontDefinitions::default();
      let proportional = fonts.families[&FontFamily::Proportional].clone();
      let mono = fonts.families[&FontFamily::Monospace].clone();
      if register_bold {
        fonts.families.insert(FontFamily::Name("bold".into()), proportional);
      }
      fonts.families.insert(FontFamily::Name("mono-bold".into()), mono);
      ctx.set_fonts(fonts);
      let mut checked = false;
      let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        let style = MarkdownStyle::default();
        let font = FontId::proportional(14.0);
        let color = ui.visuals().text_color();
        let layout =
          build_layout(ui, &markdown.tokens, font, color, None, f32::INFINITY, false, None, false, &style, None);
        let font_of = |text: &str| {
          let section = layout.job.sections.iter().find(|s| &layout.job.text[s.byte_range.as_usize()] == text).unwrap();
          section.format.font_id.clone()
        };
        assert_eq!(font_of("Plain ").family, FontFamily::Proportional);
        assert_eq!(font_of("code").family, FontFamily::Monospace);
        assert_eq!(font_of("strong").family, FontFamily::Name("mono-bold".into()));
        assert_eq!(font_of("heading").family, FontFamily::Name("mono-bold".into()));
        assert_eq!(font_of("heading").size, font_of("Title ").size);
        assert_eq!(font_of("heading").size, 14.0 * style.heading.scales[0]);
        checked = true;
      });
      output.textures_delta.clear();
      assert!(checked);
    }
  }

  /// Run `add_contents` in a context with the default egui fonts, so that rows have real font metrics.
  fn with_default_fonts(mut add_contents: impl FnMut(&mut Ui)) {
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| add_contents(ui));
    output.textures_delta.clear();
  }

  /// The height of each row of `text` in a label 200 points wide with the font size `size`.
  fn row_heights(ui: &mut Ui, text: &str, size: f32, style: &MarkdownStyle) -> Vec<f32> {
    let markdown = crate::parse(text);
    let font = FontId::proportional(size);
    let color = ui.visuals().text_color();
    let layout = build_layout(ui, &markdown.tokens, font, color, None, 200.0, false, None, false, style, None);
    let galley = ui.fonts_mut(|f| f.layout_job(layout.job));
    galley.rows.iter().map(|row| row.row.size.y).collect()
  }

  /// A row of body text is 17 points tall for 13 point text, and the same ratio for each other font size.
  /// A heading row is as tall as its font or taller, so that the glyphs of two wrapped rows do not overlap.
  /// egui rounds the row to the nearest pixel, so the test accepts half a point less.
  #[test]
  fn rows_follow_the_font_size() {
    let mut checked = false;
    with_default_fonts(|ui| {
      let style = MarkdownStyle::default();
      let long = "word ".repeat(40);
      for (size, body_row) in [(13.0, 17.0), (20.0, 26.0), (10.0, 13.0)] {
        let rows = row_heights(ui, &long, size, &style);
        assert!(rows.len() > 1, "the text wraps");
        assert!(rows.iter().all(|&height| height == body_row), "body rows {rows:?} at {size} pt");
        for (prefix, scale) in [("# ", style.heading.scales[0]), ("## ", style.heading.scales[1])] {
          let font_row = ui.fonts_mut(|f| f.row_height(&FontId::proportional(size * scale)));
          let rows = row_heights(ui, &format!("{prefix}{long}"), size, &style);
          assert!(rows.len() > 1, "the heading wraps");
          assert!(
            rows.iter().all(|&height| height + 0.5 >= font_row),
            "{prefix:?} rows {rows:?} for a font row of {font_row}"
          );
        }
      }
      checked = true;
    });
    assert!(checked);
  }

  /// Each row of body text, a blank row and a list item included, is `line_height_ratio` times the font
  /// size tall. When that is shorter than the row height of the font, each row has the row height of the
  /// font.
  #[test]
  fn body_rows_follow_the_line_height_ratio() {
    let mut checked = false;
    with_default_fonts(|ui| {
      let text = format!("{}\n\n- item\n- item", "word ".repeat(40));
      let font_row = ui.fonts_mut(|f| f.row_height(&FontId::proportional(13.0))).round();
      for (size, ratio, row) in [(11.0, 17.0 / 11.0, 17.0), (13.0, 1.0, font_row)] {
        let style = MarkdownStyle { line_height_ratio: ratio, ..Default::default() };
        let rows = row_heights(ui, &text, size, &style);
        assert!(rows.len() > 4, "the paragraph wraps");
        assert!(rows.iter().all(|&height| height == row), "rows {rows:?} at {size} pt and the ratio {ratio}");
      }
      checked = true;
    });
    assert!(checked);
  }

  /// A rule takes a row of its own, with one blank row above and below it, as between two paragraphs.
  #[test]
  fn a_rule_has_one_blank_row_on_each_side() {
    let mut checked = false;
    egui::__run_test_ui(|ui| {
      let style = MarkdownStyle::default();
      let mut galley = |text: &str| {
        let markdown = crate::parse(text);
        let font = FontId::proportional(14.0);
        let color = ui.visuals().text_color();
        let layout =
          build_layout(ui, &markdown.tokens, font, color, None, f32::INFINITY, false, None, false, &style, None);
        ui.fonts_mut(|f| f.layout_job(layout.job))
      };
      let paragraphs = galley("Above\n\nBelow");
      let rule = galley("Above\n\n---\n\nBelow");
      let line = style.line_height_ratio * 14.0;
      let added = rule.size().y - paragraphs.size().y;
      assert!((added - (style.horizontal_rule.height + line)).abs() < 0.5, "the rule added {added} points");

      checked = true;
    });
    assert!(checked);
  }

  /// Text that starts a row, such as the text after a block widget that split its paragraph, drops its
  /// leading spaces. Text in the middle of a row keeps them.
  #[test]
  fn text_that_starts_a_row_drops_its_leading_spaces() {
    let plain = crate::types::TokenStyle::default;
    let tokens = [
      Token::Text { text: pulldown_cmark::CowStr::Borrowed(" after"), style: plain() },
      Token::Text { text: pulldown_cmark::CowStr::Borrowed(" more"), style: plain() },
      Token::Newline,
      Token::Text { text: pulldown_cmark::CowStr::Borrowed("  next"), style: plain() },
    ];
    let mut checked = false;
    egui::__run_test_ui(|ui| {
      let style = MarkdownStyle::default();
      let color = ui.visuals().text_color();
      let font = FontId::proportional(14.0);
      let layout = build_layout(ui, &tokens, font, color, None, f32::INFINITY, false, None, false, &style, None);
      assert_eq!(layout.job.text, "after more\nnext");
      assert_eq!(layout.section_to_token, vec![0, 1, 2, 3]);
      checked = true;
    });
    assert!(checked);
  }

  /// Each section of the job maps to the token that wrote it, so a hover on the text after a link
  /// does not find an earlier link.
  #[test]
  fn each_section_maps_to_the_token_that_wrote_it() {
    let markdown = crate::parse("First [one](a:/one). Text.\n\nYour [two](b:/two) is empty.\n\nLast line.");
    let mut checked = false;
    egui::__run_test_ui(|ui| {
      let style = MarkdownStyle::default();
      let font = FontId::proportional(14.0);
      let color = ui.visuals().text_color();
      let layout =
        build_layout(ui, &markdown.tokens, font, color, None, f32::INFINITY, false, None, false, &style, None);

      assert_eq!(layout.section_to_token.len(), layout.job.sections.len(), "one token for each section");
      for (section, &token) in layout.job.sections.iter().zip(&layout.section_to_token) {
        let text = &layout.job.text[section.byte_range.as_usize()];
        let expected = match &markdown.tokens[token] {
          Token::Text { text, .. } | Token::Link { text, .. } => text.as_ref(),
          Token::Newline => "\n",
          other => panic!("the markdown has no {other:?}"),
        };
        assert_eq!(text, expected, "the text of a section is the text of its token");
      }
      checked = true;
    });
    assert!(checked);
  }

  /// A task item holds a transparent `[x]` or `[ ]` in a slot that is as wide for both, so the text of a
  /// checked item and of an unchecked item starts at the same x. `task_boxes` holds the character index of
  /// each placeholder and its state.
  #[test]
  fn checked_and_unchecked_task_text_starts_at_the_same_x() {
    let markdown = crate::parse("- [x] alpha\n- [ ] beta\n  - [ ] gamma\n  - [x] delta");
    let ctx = egui::Context::default();
    ctx.set_missing_glyph_policy(egui::MissingGlyphPolicy::Panic);
    let mut checked = false;
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
      let style = MarkdownStyle::default();
      let font = FontId::proportional(14.0);
      let color = ui.visuals().text_color();
      let layout =
        build_layout(ui, &markdown.tokens, font, color, None, f32::INFINITY, false, None, false, &style, None);
      let char_of = |text: &str| layout.job.text[..layout.job.text.find(text).unwrap()].chars().count();
      let scale = 14.0 / TextStyle::Body.resolve(ui.style()).size;
      let expected: Vec<(usize, bool, f32)> =
        [("[x] alpha", true), ("[ ] beta", false), ("[ ] gamma", false), ("[x] delta", true)]
          .iter()
          .map(|&(text, checked)| (char_of(text), checked, scale))
          .collect();
      assert_eq!(layout.task_boxes, expected);

      let galley = ui.fonts_mut(|f| f.layout_job(layout.job.clone()));
      let x_of = |word: &str| {
        let row =
          galley.rows.iter().find(|row| row.glyphs.iter().map(|g| g.chr).collect::<String>().contains(word)).unwrap();
        let text: String = row.glyphs.iter().map(|g| g.chr).collect();
        let index = text[..text.find(word).unwrap()].chars().count();
        row.glyphs[index].pos.x
      };
      assert_eq!(x_of("alpha"), x_of("beta"), "the text of the top level items");
      assert_eq!(x_of("gamma"), x_of("delta"), "the text of the nested items");
      checked = true;
    });
    output.textures_delta.clear();
    assert!(checked);
  }

  /// In a monospace font, `[x]` is wider than the box. The placeholder gets a smaller font, so that its glyphs
  /// stay in the slot of the box, and the row keeps the body row height.
  #[test]
  fn a_placeholder_wider_than_the_box_fits_in_the_slot() {
    let markdown = crate::parse("- [x] alpha\n- [ ] beta\n- gamma");
    let ctx = egui::Context::default();
    ctx.set_missing_glyph_policy(egui::MissingGlyphPolicy::Panic);
    let mut checked = false;
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
      let style = MarkdownStyle::default();
      let font = FontId::monospace(14.0);
      let wider = ui.fonts_mut(|f| "[x]".chars().map(|c| f.glyph_width(&font, c)).sum::<f32>());
      let side = ui.spacing().icon_width * 14.0 / TextStyle::Body.resolve(ui.style()).size;
      assert!(wider > side, "the test needs a placeholder wider than the box");
      let color = ui.visuals().text_color();
      let layout =
        build_layout(ui, &markdown.tokens, font, color, None, f32::INFINITY, false, None, false, &style, None);
      let galley = ui.fonts_mut(|f| f.layout_job(layout.job.clone()));
      let mut row_start = 0;
      let mut task_rows = 0;
      for row in &galley.rows {
        let text: String = row.glyphs.iter().map(|g| g.chr).collect();
        if let Some(&(start, ..)) = layout.task_boxes.iter().find(|&&(start, ..)| start >= row_start) {
          if start < row_start + row.glyphs.len() {
            let index = start - row_start;
            let slot_end = row.glyphs[index + 3].pos.x;
            let tolerance = 0.5;
            assert!(row.glyphs[index].pos.x >= slot_end - side - tolerance, "the start of the placeholder in {text:?}");
            assert!(row.glyphs[index + 2].max_x() <= slot_end + tolerance, "the end of the placeholder in {text:?}");
            task_rows += 1;
          }
        }
        assert_eq!(row.height(), galley.rows[2].height(), "the height of the row {text:?}");
        row_start += row.char_count_including_newline().0;
      }
      assert_eq!(task_rows, 2);
      checked = true;
    });
    output.textures_delta.clear();
    assert!(checked);
  }

  /// `needs_segmentation` decides the render path without laying out; it must agree with the
  /// segment breaks `build_layout` would have produced.
  #[test]
  fn needs_segmentation_matches_build_layout() {
    let docs = [
      "Just **plain** text with `code` and a [link](https://example.com).",
      "# Heading\n\nParagraph.\n\n---\n\nAfter the rule.",
      "- one\n- two\n  - nested\n\n1. first\n2. second",
      "Intro.\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\nOutro.",
      "> quoted **text**\n>\n> > nested",
      "Text\n\n```rust\nfn main() {}\n```\n\nMore.",
      "![alt](https://example.com/x.png)",
      "A footnote[^1].\n\n[^1]: body.",
      "- [x] done\n- [ ] todo",
    ];

    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(500.0, 2000.0));
    let style = MarkdownStyle::default();

    let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
      for doc in docs {
        for scroll_code_blocks in [false, true] {
          let md = crate::parse(doc);
          let predicted = needs_segmentation(&md.tokens, scroll_code_blocks, None);
          let built = build_layout(
            ui,
            &md.tokens,
            FontId::proportional(14.0),
            Color32::WHITE,
            None,
            ui.available_width(),
            false,
            None,
            scroll_code_blocks,
            &style,
            Default::default(),
          );
          assert_eq!(
            predicted,
            !built.segment_breaks.is_empty(),
            "scroll_code_blocks={scroll_code_blocks} disagreement on:\n{doc}"
          );
        }
      }
    });
    output.textures_delta.clear();
  }
}

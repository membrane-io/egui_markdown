//! The [`MarkdownLabel`] widget.

use std::hash::{Hash, Hasher};
use std::sync::Arc;

use egui::epaint::{
  pos2,
  text::{cursor::CCursor, CharIndex, Galley, Glyph, PlacedRow, Row},
};
use egui::{
  text::LayoutJob, text_selection::LabelSelectionState, Align, Color32, Context, CursorIcon, FontId, FontSelection, Id,
  Layout, Pos2, Rangef, Rect, Response, Sense, Stroke, TextStyle, TextWrapMode, Ui, UiBuilder, Vec2,
};

use egui::epaint::text::ByteRangeExt as _;

#[cfg(not(feature = "syntax_highlighting"))]
use crate::layout::highlight_code;
use crate::layout::{
  body_line_height, build_layout, is_later_link_run, item_block_indent, link_runs, link_text, needs_segmentation,
  section_for_char, CodeThemeArg, LayoutResult,
};
#[cfg(feature = "syntax_highlighting")]
use crate::layout::{scrolling_code_galley, StreamingCodeCache};
use crate::link::{ImageLoad, InlineWidgetRow, LinkHandler};
use crate::paint;
use crate::parser;
use crate::probe;
use crate::style::MarkdownStyle;
use crate::table;
use crate::types::{tokens_to_owned, Token};

/// The parse of the text and, on the whole-document path, its layout, in egui temp data.
#[derive(Clone, Default)]
struct CachedMarkdownLayout {
  text_hash: u64,
  /// `None` when the document takes the segmented render path, which lays out each range of text
  /// separately and so has no use for a whole-document layout.
  layout: Option<Arc<LayoutResult>>,
  /// The owned tokens, which hover and click read after a cache hit, and where the parse of the next text,
  /// such as the next delta of a streamed reply, can start.
  parse: parser::ParseState,
}

/// The layout of one range of text on the segmented path.
#[derive(Clone)]
struct CachedFlushRange {
  /// The parse generation and the frame key of the frame that last used this entry, and the end of the
  /// range then. While [`Revision::unchanged`] holds, the range holds the same tokens, so the label skips
  /// hashing them.
  generation: u64,
  frame_key: u64,
  end: usize,
  ctx_hash: u64,
  layout: Arc<LayoutResult>,
  tokens: Arc<Vec<Token<'static>>>,
}

#[cfg(not(feature = "syntax_highlighting"))]
#[derive(Clone)]
struct CachedCodeBlock {
  ctx_hash: u64,
  galley: Arc<Galley>,
}

/// Identity of everything the whole-document layout depends on: the text, the [`frame_key`], and the two
/// settings that only the whole-document path uses.
#[inline]
fn hash_text(text: &str, frame_key: u64, max_rows: Option<u32>, scroll_code_blocks: bool) -> u64 {
  let mut hasher = std::collections::hash_map::DefaultHasher::new();
  (text, frame_key, max_rows, scroll_code_blocks).hash(&mut hasher);
  hasher.finish()
}

/// Identity of everything the [`LayoutResult`] of a range of text depends on: its tokens and the
/// [`frame_key`].
///
/// The wrap width and the break flag are not in the key. `build_layout` writes them into `job.wrap`, and
/// `render_galley` writes the live values over them before egui shapes the job. A key with them would
/// rebuild each job on each frame of a resize.
#[inline]
fn hash_flush_context(tokens: &[Token<'_>], frame_key: u64) -> u64 {
  let mut hasher = std::collections::hash_map::DefaultHasher::new();
  // The id of a range holds only its start index. An edit can change the tokens of a range and keep its start
  // and its length, so the key holds the tokens.
  tokens.hash(&mut hasher);
  frame_key.hash(&mut hasher);
  hasher.finish()
}

/// What a cached entry for a range of tokens needs to know to skip hashing them.
#[derive(Clone, Copy)]
struct Revision {
  /// [`parser::ParseState::generation`] of the tokens in this frame.
  generation: u64,
  /// [`parser::ParseState::kept_from`] of the tokens in this frame.
  kept_from: Option<(u64, usize)>,
  /// [`frame_key`] of this frame.
  frame_key: u64,
}

impl Revision {
  /// Whether an entry for the tokens before `end`, last used in `generation` with `frame_key`, still
  /// holds the same tokens and inputs. It does when nothing was parsed since, or when this parse kept
  /// those tokens from the parse that the entry was last used in.
  fn unchanged(&self, generation: u64, frame_key: u64, end: usize) -> bool {
    frame_key == self.frame_key
      && (generation == self.generation
        || self.kept_from.is_some_and(|(kept_generation, kept)| generation == kept_generation && end <= kept))
  }
}

/// The inputs other than the tokens that a cached layout or height depends on: the style, the size of
/// code blocks, the link handler, the font, the color, the egui visuals and the egui sizes that
/// [`build_layout`] and the tables read, the code theme, and the [`fonts_epoch`]. It costs the same on every frame,
/// whatever the length of the document.
///
/// Each value that [`build_layout`] reads from `ui` must be here. The wrap width and the break flag are
/// not, because the label applies them to the job on each frame.
fn frame_key(
  ui: &Ui,
  style: &MarkdownStyle,
  code_font_size: f32,
  handler: Option<&dyn LinkHandler>,
  font: &FontId,
  color: Color32,
  code_theme: CodeThemeArg<'_>,
) -> u64 {
  let visuals = ui.visuals();
  let code = &visuals.code;
  let mut hasher = std::collections::hash_map::DefaultHasher::new();
  (style, code_font_size.to_bits(), handler.map(|h| h.id()), font, color).hash(&mut hasher);
  (visuals.dark_mode, visuals.hyperlink_color, visuals.strong_text_color()).hash(&mut hasher);
  (code.text_color, code.stroke, code.corner_radius, code.margin).hash(&mut hasher);
  // The size of a table follows its cell margins and the widths of its lines.
  let table = &visuals.table;
  let line_widths = [table.outer_stroke, table.header_stroke, table.row_stroke, table.column_stroke];
  (table.cell_margin, line_widths.map(|stroke| stroke.width.to_bits())).hash(&mut hasher);
  // A task list box is as wide as the egui checkbox at the body size.
  (ui.spacing().icon_width.to_bits(), TextStyle::Body.resolve(ui.style()).size.to_bits()).hash(&mut hasher);
  // The blank row next to a code block holds the space between two blocks, which holds the item spacing.
  ui.spacing().item_spacing.y.to_bits().hash(&mut hasher);
  (code_theme_identity(ui, code_theme), fonts_epoch(ui.ctx())).hash(&mut hasher);
  hasher.finish()
}

/// The identity of the syntect theme that a code block in the layout uses.
#[cfg(feature = "syntax_highlighting")]
fn code_theme_identity(ui: &Ui, code_theme: CodeThemeArg<'_>) -> usize {
  crate::layout::theme_identity_ptr(ui, code_theme)
}

#[cfg(not(feature = "syntax_highlighting"))]
fn code_theme_identity(_ui: &Ui, _code_theme: CodeThemeArg<'_>) -> usize {
  0
}

/// Identity of everything a block's height depends on, except the width: the block token, the style
/// and the font. It does not change when text elsewhere in the document does.
#[inline]
fn hash_block(token: &Token<'_>, style: &MarkdownStyle, font: &FontId) -> u64 {
  let mut hasher = std::collections::hash_map::DefaultHasher::new();
  token.hash(&mut hasher);
  style.hash(&mut hasher);
  font.hash(&mut hasher);
  hasher.finish()
}

/// The state of [`fonts_epoch`] in one viewport.
#[derive(Clone)]
struct FontsEpoch {
  /// The pass that last laid out `probe`.
  pass: u64,
  epoch: u64,
  probe: Arc<Galley>,
}

/// A number that changes when the fonts change or egui resets the font atlas.
///
/// A layout depends on the fonts: a cached [`LayoutResult`] holds the width of list markers and of code
/// indents, and a scrolling code block keeps its galley, which holds the position of each glyph in the font
/// atlas. After `Context::set_fonts` or an atlas reset, which egui does when the atlas is more than 80% full,
/// these values are wrong. egui has no public signal for these changes, but it clears its galley cache on each
/// of them. So on the first call in a pass, this lays out a small fixed job and compares the galley with the
/// galley of the last pass. A different galley gives a new epoch. A later call in the same pass reads only the
/// epoch.
///
/// egui also drops a galley that a pass did not use. Each label calls this function in each pass through
/// [`frame_key`], so the probe stays in the cache while a label shows. After a pass in which no label of the
/// viewport shows, the epoch changes one time more than it must, and each label lays out again one time.
///
/// The cost is one small layout lookup per pass, shared by all labels of the viewport. The font atlas is shared
/// by all viewports, but egui keeps a galley cache for each viewport, so each viewport has its own probe.
///
/// TODO(egui#3023): read a generation counter of the fonts if egui adds one, and remove the probe.
fn fonts_epoch(ctx: &Context) -> u64 {
  let id = fonts_epoch_id(ctx);
  let pass = ctx.cumulative_pass_nr();
  let previous = ctx.data(|d| d.get_temp::<FontsEpoch>(id));
  if let Some(previous) = previous.as_ref().filter(|previous| previous.pass == pass) {
    return previous.epoch;
  }
  let job = LayoutJob::simple("x".to_owned(), FontId::monospace(8.0), Color32::WHITE, f32::INFINITY);
  let probe = ctx.fonts_mut(|f| f.layout_job(job));
  // The stored probe keeps the old galley alive, so a new galley cannot have its address.
  let epoch = match previous {
    Some(previous) if Arc::ptr_eq(&previous.probe, &probe) => previous.epoch,
    Some(previous) => previous.epoch.wrapping_add(1),
    None => 0,
  };
  ctx.data_mut(|d| d.insert_temp(id, FontsEpoch { pass, epoch, probe }));
  epoch
}

/// Where [`fonts_epoch`] keeps its [`FontsEpoch`] for the current viewport.
fn fonts_epoch_id(ctx: &Context) -> Id {
  Id::unique(("egui_markdown_fonts_epoch", ctx.viewport_id()))
}

/// Identity of everything a scrolling code-block galley depends on except the source text.
#[cfg(feature = "syntax_highlighting")]
#[inline]
fn hash_code_block_identity(
  ui: &Ui,
  language: &str,
  code_font_size: f32,
  dark_mode: bool,
  pixels_per_point: f32,
  code_theme: CodeThemeArg<'_>,
  fonts_epoch: u64,
) -> u64 {
  let mut hasher = std::collections::hash_map::DefaultHasher::new();
  language.hash(&mut hasher);
  code_font_size.to_bits().hash(&mut hasher);
  dark_mode.hash(&mut hasher);
  pixels_per_point.to_bits().hash(&mut hasher);
  crate::layout::theme_identity_ptr(ui, code_theme).hash(&mut hasher);
  fonts_epoch.hash(&mut hasher);
  hasher.finish()
}

#[cfg(not(feature = "syntax_highlighting"))]
#[inline]
fn hash_code_block_context(
  text: &str,
  language: &str,
  code_font_size: f32,
  theme: &egui_extras::syntax_highlighting::CodeTheme,
  color: Color32,
  pixels_per_point: f32,
  fonts_epoch: u64,
) -> u64 {
  let mut hasher = std::collections::hash_map::DefaultHasher::new();
  text.hash(&mut hasher);
  language.hash(&mut hasher);
  code_font_size.to_bits().hash(&mut hasher);
  theme.hash(&mut hasher);
  color.hash(&mut hasher);
  pixels_per_point.to_bits().hash(&mut hasher);
  fonts_epoch.hash(&mut hasher);
  hasher.finish()
}

/// The images of a block that load, with a size that changes when they do: the URL of each, and the max width that
/// [`crate::image::image_size`] measured it at.
type LoadingImages = Arc<[(String, f32)]>;

/// The measured size of a block, and the keys it is valid for.
#[derive(Clone)]
struct BlockSize {
  /// The parse generation and the frame key when the block was last measured or culled. While
  /// [`Revision::unchanged`] holds, the block is the same, and the label skips `block_hash`.
  generation: u64,
  frame_key: u64,
  /// [`hash_block`] of the block, for a frame where the revision cannot vouch for it.
  block_hash: u64,
  /// The available width when the block was measured. The height of an image that shrinks to the width
  /// depends on it.
  width: f32,
  /// The width from the left edge of the available space to the right edge of the block. An image or a table
  /// can be narrower than the available width.
  block_width: f32,
  height: f32,
  /// The images of the block that were loading when it was measured, if any. The size holds until one of them
  /// stops loading.
  loading: Option<LoadingImages>,
}

impl BlockSize {
  fn size(&self) -> Vec2 {
    Vec2::new(self.block_width, self.height)
  }
}

/// The cached size of the block at token `index`, when it is still valid at the available `width`.
fn cached_block_size(
  ui: &Ui,
  block_sz_id: Id,
  revision: Revision,
  index: usize,
  width: f32,
  block_hash: impl FnOnce() -> u64,
) -> Option<BlockSize> {
  let cached = ui.data(|d| d.get_temp::<BlockSize>(block_sz_id))?;
  let valid = cached.width == width
    && (revision.unchanged(cached.generation, cached.frame_key, index + 1)
      || (cached.frame_key == revision.frame_key && cached.block_hash == block_hash()));
  if !valid {
    return None;
  }
  if cached.generation != revision.generation {
    ui.data_mut(|d| d.insert_temp(block_sz_id, BlockSize { generation: revision.generation, ..cached.clone() }));
  }
  Some(cached)
}

/// Allocate the space of a block outside the view, from its cached size, and return `true`. Return `false`
/// when the block is in the view or has no valid size. The size is valid only at the available width that the
/// block was measured at, so a panel that shrinks does not keep the width of an earlier frame. A block narrower
/// than the available width keeps its width, so that a label that hugs its content, and `calculate_size`, which
/// culls each block that it knows, measure it as `show` shows it. The block is in the view when the space across
/// the available width is.
///
/// A block with an image that loads keeps the size that it has while the image loads. The label asks for each such
/// image on each frame, as a layout would, and lays out the block once one of them has loaded or failed, so that
/// the image takes its size also outside the view.
fn try_cull_block(
  ui: &mut Ui,
  out: &mut Rendered,
  block_sz_id: Id,
  revision: Revision,
  index: usize,
  block_hash: impl FnOnce() -> u64,
) -> bool {
  let Some(cached) = cached_block_size(ui, block_sz_id, revision, index, ui.available_width(), block_hash) else {
    return false;
  };
  let size = cached.size();
  // The test for the view takes the whole available width. A block narrower than that, such as an image, can be out
  // of a view that scrolls sideways while the space after it is in the view.
  let est_rect = Rect::from_min_size(ui.available_rect_before_wrap().min, Vec2::new(ui.available_width(), size.y));
  if ui.is_rect_visible(est_rect) {
    return false;
  }
  let loading = cached.loading.as_deref().unwrap_or_default();
  if loading.iter().any(|(url, max_width)| !crate::image::loads(ui, url, *max_width)) {
    return false;
  }
  probe::count!(BlockCulled);
  out.add(ui.allocate_space(size).1);
  true
}

/// Cache the size of the block at token `index`, which starts at `before` and shows in `rect`, with the images of
/// the block that load.
#[allow(clippy::too_many_arguments)]
fn cache_block_size(
  ui: &mut Ui,
  block_sz_id: Id,
  revision: Revision,
  index: usize,
  block_hash: impl FnOnce() -> u64,
  before: Pos2,
  rect: Rect,
  loading: Vec<(String, f32)>,
) {
  let height = ui.min_rect().bottom() - before.y;
  // This assumes a left-aligned Ui. In a Ui that centers its content or aligns it to the right, the width runs
  // from the left edge of the available space to the right edge of the block, which is wider than the block, and a
  // justified Ui stretches the space that a culled block allocates to the available width. Then a block can
  // measure wider than it shows, up to the available width, as it did when a culled block took the available width.
  let block_width = (rect.right() - before.x).max(0.0);
  let cached = ui.data(|d| d.get_temp::<BlockSize>(block_sz_id));
  let block_hash = match cached {
    Some(cached) if revision.unchanged(cached.generation, cached.frame_key, index + 1) => cached.block_hash,
    _ => block_hash(),
  };
  let frame_key = revision.frame_key;
  let width = ui.available_width();
  let loading = (!loading.is_empty()).then(|| LoadingImages::from(loading));
  let generation = revision.generation;
  let block = BlockSize { generation, frame_key, block_hash, width, block_width, height, loading };
  ui.data_mut(|d| d.insert_temp(block_sz_id, block));
}

/// What the layout does with a token that is wider than the available width.
///
/// This setting is independent of [`MarkdownLabel::wrap_mode`]. The wrap mode selects
/// whether the box wraps, truncates, or extends. This enum selects what happens when one
/// run of characters still does not fit.
///
/// The variants are close to the CSS `overflow-wrap` and `word-break` properties.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum OverflowWrap {
  /// Break at a word boundary, a dash or a punctuation mark. A row that has none of these
  /// breaks between two characters, so the text does not overrun the box.
  ///
  /// This is close to CSS `overflow-wrap: break-word`.
  #[default]
  Normal,
  /// Break between any two characters when the row reaches `max_width`.
  ///
  /// This matches CSS `word-break: break-all`. It can split an ordinary sentence inside
  /// a word.
  BreakAll,
}

/// The wrap settings of one render.
struct ResolvedWrap {
  mode: TextWrapMode,
  max_width: f32,
  break_anywhere: bool,
  max_rows: Option<u32>,
}

/// What [`MarkdownLabel::show`] returns.
pub struct MarkdownLabelOutput {
  /// The response of the whole label. Its rect is all the space that the label allocated: the text, the
  /// tables, the images, the code blocks and the block widgets. It is hovered when the pointer is anywhere on
  /// the label. It is clicked only when the click is on the text. A table, an image, a scrolling code block
  /// and a block widget handle their own clicks.
  pub response: Response,

  /// True when the user clicked a link in this frame. The label handles that click itself, so a parent
  /// that reacts to `response.clicked()` must ignore it.
  pub link_clicked: bool,
}

/// What the render collects for [`MarkdownLabelOutput`].
struct Rendered {
  /// The union of the responses of the text.
  text: Option<Response>,
  link_clicked: bool,
  /// The union of the rects that the label allocated.
  rect: Rect,
}

impl Rendered {
  fn new() -> Self {
    Self { text: None, link_clicked: false, rect: Rect::NOTHING }
  }

  fn add(&mut self, rect: Rect) {
    self.rect = self.rect.union(rect);
  }

  fn add_text(&mut self, response: Response) {
    self.add(response.rect);
    self.text = Some(match self.text.take() {
      Some(text) => text.union(response),
      None => response,
    });
  }
}

/// A widget that renders markdown text.
///
/// The label parses the text, lays it out and paints it, with selectable text, links that react to a
/// click, code blocks, tables, images, blockquotes and lists. It keeps its caches in egui temp data under
/// `id`. Give a text that grows, such as a streamed reply, the same `id` on each frame.
///
/// # Example
///
/// ```no_run
/// # use eframe::egui;
/// fn ui(ui: &mut egui::Ui) {
///     egui_markdown::MarkdownLabel::new(ui.make_persistent_id("md"), "**Hello** world")
///         .show(ui);
/// }
/// ```
pub struct MarkdownLabel<'a> {
  id: Id,
  text: &'a str,
  font: Option<FontId>,
  max_lines: Option<u32>,
  wrap_mode: Option<TextWrapMode>,
  overflow_wrap: OverflowWrap,
  selectable: bool,
  interactable: bool,
  link_handler: Option<&'a dyn LinkHandler>,
  #[allow(clippy::type_complexity)]
  code_block_buttons: Option<&'a dyn Fn(&mut Ui, &str, &str)>,
  code_block_buttons_on_hover: bool,
  scroll_code_blocks: bool,
  shrink_code_blocks: bool,
  hug_content: bool,
  code_block_min_width: Option<f32>,
  style: Option<&'a MarkdownStyle>,
  heal: bool,
  #[allow(clippy::type_complexity)]
  map_job: Option<Box<dyn Fn(&Context, LayoutJob) -> LayoutJob + 'a>>,
  #[cfg(feature = "syntax_highlighting")]
  code_theme: Option<&'a syntect::highlighting::Theme>,
}

impl<'a> MarkdownLabel<'a> {
  /// A label with the widget id `id` for the markdown `text`.
  pub fn new(id: Id, text: &'a str) -> Self {
    Self {
      id,
      text,
      font: None,
      max_lines: None,
      wrap_mode: None,
      overflow_wrap: OverflowWrap::Normal,
      selectable: true,
      interactable: true,
      link_handler: None,
      code_block_buttons: None,
      code_block_buttons_on_hover: false,
      scroll_code_blocks: false,
      shrink_code_blocks: false,
      hug_content: false,
      code_block_min_width: None,
      style: None,
      heal: false,
      map_job: None,
      #[cfg(feature = "syntax_highlighting")]
      code_theme: None,
    }
  }

  /// The font of the body text. The default is the font of the egui `Ui`.
  pub fn font(self, font: FontId) -> Self {
    Self { font: Some(font), ..self }
  }

  /// The largest number of rows that the label shows.
  ///
  /// With [`Self::truncate`], the label elides the text after this number of rows, as a CSS line clamp
  /// does. Without `max_lines`, truncate shows one row.
  ///
  /// A document with a table, an image, a blockquote, a block widget link or a scrolling code block
  /// ignores this limit and shows all of its rows.
  pub fn max_lines(self, n: u32) -> Self {
    Self { max_lines: Some(n), ..self }
  }

  /// The wrap mode of the label. Without it, the label uses [`Ui::wrap_mode`], as [`egui::Label`] does.
  pub fn wrap_mode(self, wrap_mode: TextWrapMode) -> Self {
    Self { wrap_mode: Some(wrap_mode), ..self }
  }

  /// Set the wrap mode to [`TextWrapMode::Wrap`].
  pub fn wrap(self) -> Self {
    self.wrap_mode(TextWrapMode::Wrap)
  }

  /// Set the wrap mode to [`TextWrapMode::Truncate`].
  ///
  /// The label elides the text after [`Self::max_lines`] rows, or after one row. Truncate lets egui break a
  /// row between any two characters, as [`OverflowWrap::BreakAll`] does. The egui docs of
  /// `TextWrapping::break_anywhere` advise this when `max_rows` is 1. [`Self::overflow_wrap`] has no effect.
  /// The limits of [`Self::max_lines`] apply.
  pub fn truncate(self) -> Self {
    self.wrap_mode(TextWrapMode::Truncate)
  }

  /// Set the wrap mode to [`TextWrapMode::Extend`]. The label does not wrap and does not truncate.
  pub fn extend(self) -> Self {
    self.wrap_mode(TextWrapMode::Extend)
  }

  /// Where to break a run of text that is wider than the available width. The default is
  /// [`OverflowWrap::Normal`]. It has no effect with [`Self::extend`], which does not wrap, and with
  /// [`Self::truncate`], which lets egui break a row between any two characters.
  pub fn overflow_wrap(self, overflow_wrap: OverflowWrap) -> Self {
    Self { overflow_wrap, ..self }
  }

  /// Enable or disable text selection. Default: `true`.
  ///
  /// As on [`egui::Label`], a shift-click extends the current selection. An app that gives Shift
  /// another meaning can pass `!ui.input(|i| i.modifiers.shift)` here.
  pub fn selectable(self, selectable: bool) -> Self {
    Self { selectable, ..self }
  }

  /// Turn the interaction of the label on or off: links, hover and text selection. Default: `true`.
  pub fn interactable(self, interactable: bool) -> Self {
    Self { interactable, ..self }
  }

  /// The [`LinkHandler`] that styles the links and reacts to a click on a link.
  pub fn link_handler(self, handler: &'a dyn LinkHandler) -> Self {
    Self { link_handler: Some(handler), ..self }
  }

  /// Add buttons, such as a copy button, to each code block. The label calls `f(ui, code, language)` with a
  /// right-to-left `ui` over the top 24 points of the code block.
  pub fn code_block_buttons(self, f: &'a dyn Fn(&mut Ui, &str, &str)) -> Self {
    Self { code_block_buttons: Some(f), ..self }
  }

  /// Fade in the [`Self::code_block_buttons`] of a code block while the pointer is over that code block, so that
  /// they do not cover the code the rest of the time. Default: `false`.
  ///
  /// As with egui's floating scroll bars, the hidden buttons are still there: a touch, the keyboard and a screen
  /// reader can reach them.
  pub fn code_block_buttons_on_hover(self, on_hover: bool) -> Self {
    Self { code_block_buttons_on_hover: on_hover, ..self }
  }

  /// Show each code block as a separate widget that scrolls horizontally. Default: `false`.
  ///
  /// A long line of code then scrolls and does not wrap. Without this, a code block is text in the galley of
  /// the label, and a long line wraps.
  pub fn scroll_code_blocks(self, scroll: bool) -> Self {
    Self { scroll_code_blocks: scroll, ..self }
  }

  /// Make each scrolling code block as wide as its content, not as wide as the available width.
  /// Default: `false`. It has an effect only with [`Self::scroll_code_blocks`].
  ///
  /// Use it in a tooltip or a popup that is as wide as its content.
  pub fn shrink_code_blocks(self, shrink: bool) -> Self {
    Self { shrink_code_blocks: shrink, ..self }
  }

  /// Make the label as wide as its content, not as wide as the available width. Default: `false`. The text
  /// still wraps at the available width.
  ///
  /// The code block backgrounds and the horizontal rules then end at the right edge of the label, not at
  /// the right edge of the available space.
  pub fn hug_content(self, hug: bool) -> Self {
    Self { hug_content: hug, ..self }
  }

  /// The smallest width of a code block with [`Self::shrink_code_blocks`]. A width larger than the available
  /// width has the available width.
  ///
  /// A container that is as wide as its content can give each code block the width of its widest child, for
  /// example from a measure on the previous frame.
  pub fn code_block_min_width(self, width: Option<f32>) -> Self {
    Self { code_block_min_width: width, ..self }
  }

  /// Run [`crate::heal`] on the text before the parse. Default: `false`.
  ///
  /// Turn this on while the text streams in, for example from an LLM. Heal closes an open code
  /// fence, emphasis, inline code, link or table, and it holds back a marker at the end of the text
  /// until the text after it shows what the marker is. Turn it off when the text is complete: a
  /// complete document that ends in `[x]` heals into a link, because more text could make it one.
  pub fn heal(self, heal: bool) -> Self {
    Self { heal, ..self }
  }

  /// Change the [`LayoutJob`] just before egui shapes it into a galley. Pass `None` to keep the job.
  ///
  /// The label caches the job before the map, so the map can change on each frame. On the segmented path,
  /// the map applies only to a range of text that ends the document. When the document ends with a block,
  /// the map has no effect.
  ///
  /// A map that hides the end of the text (alpha 0, as a reveal does) makes the label allocate only
  /// the rows that show. The hidden rows stay in the layout below the allocation, so the caller must
  /// draw nothing below the label until all of its text shows.
  ///
  /// A map that splits or rebuilds the sections must keep the layout of the job:
  /// - Keep each section that holds no text, with its `leading_space` and `wrap_indent`. Such a section holds
  ///   the indent of a list item, so a map that drops it moves the item to the left edge.
  /// - Give the `leading_space` of a section to its first piece only, and its `wrap_indent` to each piece.
  /// - Keep a section with a background, as inline code has, in one piece. Each piece of a split section takes
  ///   the left and right `background_margin` in the layout, so the text after the split moves. egui paints one
  ///   background behind neighboring pieces with the same background fields, so only a map that changes those
  ///   fields of a piece, as a fade of the background color does, paints its own corners and stroke.
  /// - Split only where a word starts. egui shapes each section on its own, so a split inside a word drops the
  ///   kerning between the two characters at the split.
  /// - Keep a section in one piece when a split would change the script that egui guesses for a piece. egui
  ///   shapes each line of a section in runs of one font, and guesses the script of each run from its first
  ///   character with a script, which skips spaces, digits, punctuation and combining marks. The script gives the
  ///   direction and the shaper. So a piece that starts with a word in another script than its section shapes
  ///   differently: a right-to-left word, as Hebrew and Arabic have, reverses the order of its glyphs, and a
  ///   Devanagari or Khmer word after Latin text moves its marks when one font draws both, as a font for many
  ///   scripts, or the missing glyphs of the primary font, do. A map that checks only for right-to-left text still
  ///   changes such words.
  /// - Keep a section with right-to-left text in one piece, even when it holds one script. egui has no bidi, and
  ///   places the pieces from left to right, so a split reverses the order of the right-to-left words.
  ///
  /// These rules hold for egui 0.38, which places the sections of a row from left to right and has no bidi. Check
  /// them again when egui changes how it lays out text.
  ///
  /// The `fade.rs` module of the `streaming` example fades in the newest words this way.
  pub fn map_job<F>(self, f: Option<F>) -> Self
  where
    F: for<'c> Fn(&'c Context, LayoutJob) -> LayoutJob + 'a,
  {
    Self { map_job: f.map(|f| Box::new(f) as _), ..self }
  }

  /// The style of this label.
  ///
  /// Without it, the label uses the style that [`crate::set_style`] installed for the context, or
  /// [`MarkdownStyle::default`].
  pub fn style(self, style: &'a MarkdownStyle) -> Self {
    Self { style: Some(style), ..self }
  }

  /// The syntect theme of the code blocks of this label.
  ///
  /// Without it, the label uses the themes that [`crate::set_code_themes`] installed, or the built-in
  /// `base16-ocean` theme for the current dark mode.
  #[cfg(feature = "syntax_highlighting")]
  pub fn code_theme(self, theme: &'a syntect::highlighting::Theme) -> Self {
    Self { code_theme: Some(theme), ..self }
  }

  /// The wrap mode, the wrap width, the break flag and the row limit of this frame.
  fn resolve_wrap(&self, ui: &Ui) -> ResolvedWrap {
    let mode = self.wrap_mode.unwrap_or_else(|| ui.wrap_mode());
    match mode {
      TextWrapMode::Extend => {
        ResolvedWrap { mode, max_width: f32::INFINITY, break_anywhere: false, max_rows: self.max_lines }
      }
      TextWrapMode::Wrap => ResolvedWrap {
        mode,
        max_width: ui.available_width(),
        break_anywhere: matches!(self.overflow_wrap, OverflowWrap::BreakAll),
        max_rows: self.max_lines,
      },
      TextWrapMode::Truncate => ResolvedWrap {
        mode,
        max_width: ui.available_width(),
        break_anywhere: true,
        max_rows: Some(self.max_lines.unwrap_or(1)),
      },
    }
  }

  /// Write the wrap width and the break flag of this frame into a cached job, which does not hold them.
  fn apply_live_wrap(wrap: &ResolvedWrap, job: &mut LayoutJob) {
    job.wrap.max_width = wrap.max_width;
    job.wrap.break_anywhere = wrap.break_anywhere;
  }

  /// The code theme of this label, for the layout functions.
  #[cfg(feature = "syntax_highlighting")]
  fn code_theme_arg(&self) -> CodeThemeArg<'_> {
    self.code_theme
  }

  /// Always `None`, because the crate has no code themes without syntax highlighting.
  #[cfg(not(feature = "syntax_highlighting"))]
  fn code_theme_arg(&self) -> CodeThemeArg<'_> {
    None
  }

  /// Render the markdown in `ui`.
  pub fn show(self, ui: &mut Ui) -> MarkdownLabelOutput {
    let mut out = Rendered::new();
    self.render(ui, &mut out);
    // As in `Frame::show`, the hover sense comes after the contents, so it is on top of them. The pointer on a
    // table cell or a code block then hovers the label, and the cell or the block still gets the click.
    let hover = ui.interact(out.rect, self.id, Sense::hover());
    let response = match out.text {
      Some(text) => hover.union(text),
      None => hover,
    };
    MarkdownLabelOutput { response, link_clicked: out.link_clicked }
  }

  /// The size of the rendered markdown, measured without painting or interaction.
  ///
  /// This runs the same render as [`Self::show`] in an invisible child [`Ui`], so it counts tables,
  /// blockquotes, images and scrolling code blocks, and it heals the text when [`Self::heal`] is on.
  /// The two calls share their caches, so a `show` after a `calculate_size` in the same frame costs
  /// little. The width is the width of the content, as with [`Self::hug_content`], so a caller can size a
  /// button or a chip to the text. A scrolling code block fills the available width, so a document with
  /// one measures that wide.
  ///
  /// The width is exact in a left-aligned [`Ui`]. In a `Ui` that centers its content, aligns it to the
  /// right or justifies it, an image or a table narrower than the available width can measure wider than it
  /// shows, up to the available width.
  ///
  /// The measure culls each block whose size it knows. A block with an image that loads keeps its size only until
  /// the image loads, so the measure, like `show`, takes the size of the image when it loads, also without a `show`.
  pub fn calculate_size(&self, ui: &mut Ui) -> Vec2 {
    let measure_id = self.id.with("calculate_size");
    let mut out = Rendered::new();
    let builder = UiBuilder::new().id_salt(measure_id).max_rect(ui.available_rect_before_wrap()).invisible();
    let mut child = ui.new_child(builder);
    self.render(&mut child, &mut out);
    child.min_rect().size()
  }

  /// Lay out the text of the markdown as one galley, allocate its size, and return the galley position,
  /// the galley, and the response. The caller paints the galley.
  ///
  /// The galley holds text only. A table, an image, a block widget and a scrolling code block have no
  /// text to lay out, so they are left out. A blockquote shows its text without its bar. A task list item
  /// shows no box, because the caller paints only the galley. Use [`Self::show`] to render those. The text
  /// is healed when [`Self::heal`] is on.
  pub fn layout_in_ui(self, ui: &mut Ui) -> (Pos2, Arc<Galley>, Response) {
    let context_style = egui_markdown_style::global_style(ui.ctx());
    let style = self.style.unwrap_or(context_style.as_ref());
    let color = ui.visuals().text_color();
    let text = if self.heal { parser::heal(self.text) } else { std::borrow::Cow::Borrowed(self.text) };
    let md = parser::parse(&text);
    let font = self.font.clone().unwrap_or_else(|| FontSelection::Default.resolve(ui.style()));
    let code_theme = self.code_theme_arg();
    let wrap = self.resolve_wrap(ui);
    let result = build_layout(
      ui,
      &md.tokens,
      font,
      color,
      wrap.max_rows,
      wrap.max_width,
      wrap.break_anywhere,
      self.link_handler,
      false,
      style,
      code_theme,
    );

    let mut job = result.job;
    job.halign = ui.layout().horizontal_placement();
    job.justify = ui.layout().horizontal_justify();

    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let sense = if self.interactable { Sense::click_and_drag() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(galley.size(), sense);
    set_label_widget_info(ui, &response, &galley);

    let galley_pos = match galley.job.halign {
      Align::LEFT => rect.left_top(),
      Align::Center => rect.center_top(),
      Align::RIGHT => rect.right_top(),
    };

    (galley_pos, galley, response)
  }

  fn render(&self, ui: &mut Ui, out: &mut Rendered) {
    probe::scope!("md::render");
    let context_style = egui_markdown_style::global_style(ui.ctx());
    let style = self.style.unwrap_or(context_style.as_ref());
    let code_font_size = style.code_font_size(ui.style());
    let color = ui.visuals().text_color();
    let font = self.font.clone().unwrap_or_else(|| FontSelection::Default.resolve(ui.style()));

    let cache_id = self.id.with("md_cache");
    let cached: Option<CachedMarkdownLayout> = ui.data(|d| d.get_temp(cache_id));

    // The text before the last resume point of the previous parse heals to itself, so a streamed reply
    // heals only its end.
    let healed;
    let text = if self.heal {
      probe::scope!("md::heal");
      healed = match &cached {
        Some(cached) => cached.parse.heal(self.text),
        None => parser::heal(self.text),
      };
      &*healed
    } else {
      self.text
    };

    let frame_key = frame_key(ui, style, code_font_size, self.link_handler, &font, color, self.code_theme_arg());
    let text_hash = hash_text(text, frame_key, self.resolve_wrap(ui).max_rows, self.scroll_code_blocks);
    let revision =
      |parse: &parser::ParseState| Revision { generation: parse.generation, kept_from: parse.kept_from, frame_key };

    if let Some(ref cached) = cached {
      if cached.text_hash == text_hash {
        probe::count!(DocumentHit);
        let tokens = Arc::clone(&cached.parse.tokens);
        let revision = revision(&cached.parse);

        let Some(layout) = cached.layout.clone() else {
          self.render_segmented(ui, &tokens, &font, color, style, code_font_size, revision, out);
          return;
        };

        self.render_galley(
          ui,
          &tokens,
          layout.job.clone(),
          &layout.section_to_token,
          &layout.code_block_spans,
          &layout.code_block_info,
          &layout.hr_positions,
          &layout.task_boxes,
          &layout.inline_widget_spans,
          color,
          style,
          true,
          out,
        );
        return;
      }
    }

    // Cache miss. Take the cached entry out of the map, so that its tokens have no other owner and the
    // parse can keep them up to its resume point without a copy.
    drop(cached);
    let previous = ui.data_mut(|d| d.remove_temp::<CachedMarkdownLayout>(cache_id)).map(|cached| cached.parse);
    probe::count!(DocumentMiss);
    let parse = {
      probe::scope!("md::parse");
      parser::ParseState::parse(text, previous)
    };
    let tokens = Arc::clone(&parse.tokens);
    let revision = revision(&parse);

    // Decide the render path before laying anything out: a whole-document layout is useless
    // to the segmented path, and building one per keystroke doubles the cost of every edit.
    if needs_segmentation(&tokens, self.scroll_code_blocks, self.link_handler) {
      ui.data_mut(|d| d.insert_temp(cache_id, CachedMarkdownLayout { text_hash, layout: None, parse }));
      self.render_segmented(ui, &tokens, &font, color, style, code_font_size, revision, out);
      return;
    }

    let code_theme = self.code_theme_arg();
    let wrap = self.resolve_wrap(ui);
    probe::count!(DocumentLayout);
    probe::scope!("md::build_layout");
    let layout = build_layout(
      ui,
      &tokens,
      font.clone(),
      color,
      wrap.max_rows,
      wrap.max_width,
      wrap.break_anywhere,
      self.link_handler,
      self.scroll_code_blocks,
      style,
      code_theme,
    );
    debug_assert!(layout.segment_breaks.is_empty(), "needs_segmentation disagrees with build_layout");
    let layout = Arc::new(layout);

    ui.data_mut(|d| {
      d.insert_temp(cache_id, CachedMarkdownLayout { text_hash, layout: Some(Arc::clone(&layout)), parse });
    });

    self.render_galley(
      ui,
      &tokens,
      layout.job.clone(),
      &layout.section_to_token,
      &layout.code_block_spans,
      &layout.code_block_info,
      &layout.hr_positions,
      &layout.task_boxes,
      &layout.inline_widget_spans,
      color,
      style,
      true,
      out,
    );
  }

  #[allow(clippy::too_many_arguments)]
  fn render_segmented(
    &self,
    ui: &mut Ui,
    tokens: &[Token<'_>],
    font: &FontId,
    color: Color32,
    style: &MarkdownStyle,
    code_font_size: f32,
    revision: Revision,
    out: &mut Rendered,
  ) {
    self.render_token_range(ui, tokens, font, color, 0, tokens.len(), style, code_font_size, revision, out);
  }

  /// Render the tokens `start..end` on the segmented path: each run of text as a galley, each block as a
  /// widget, and each blockquote as a child `Ui` that renders its own tokens.
  #[allow(clippy::too_many_arguments)]
  fn render_token_range(
    &self,
    ui: &mut Ui,
    tokens: &[Token<'_>],
    font: &FontId,
    color: Color32,
    start: usize,
    end: usize,
    style: &MarkdownStyle,
    code_font_size: f32,
    revision: Revision,
    out: &mut Rendered,
  ) {
    let mut text_start = start;
    let mut i = start;

    let block_spacing = style.block_spacing;
    // Add block spacing before a block when content comes before it.
    let before_block = |had_content: bool, ui: &mut Ui| {
      if had_content {
        ui.add_space(block_spacing);
      }
    };
    // After a block, skip the newlines that follow it. Add block spacing only when content follows, as
    // `before_block` does, so that a block at the end leaves no space below it.
    let after_block = |i: &mut usize, text_start: &mut usize, end: usize, ui: &mut Ui| {
      while *text_start < end && is_blank(&tokens[*text_start]) {
        *text_start += 1;
        *i += 1;
      }
      if *text_start < end {
        ui.add_space(block_spacing);
      }
    };

    while i < end {
      match &tokens[i] {
        Token::Table(data) => {
          let had_content = has_content(&tokens[text_start..i]);
          self.flush_text_range(ui, tokens, font, color, text_start, i, style, revision, out);
          before_block(had_content, ui);
          let block_sz_id = self.id.with(("block_sz", i));
          if try_cull_block(ui, out, block_sz_id, revision, i, || hash_block(&tokens[i], style, font)) {
            i += 1;
            text_start = i;
            after_block(&mut i, &mut text_start, end, ui);
            continue;
          }
          probe::count!(BlockRendered);
          let before = ui.available_rect_before_wrap().min;
          let (rect, link_clicked, loading) = table::show_table(
            ui,
            self.id.with(("table", i)),
            data,
            font,
            color,
            &style.inline_code,
            self.link_handler,
            self.interactable,
          );
          out.add(rect);
          out.link_clicked |= link_clicked;
          let hash = || hash_block(&tokens[i], style, font);
          cache_block_size(ui, block_sz_id, revision, i, hash, before, rect, loading);
          i += 1;
          text_start = i;
          after_block(&mut i, &mut text_start, end, ui);
        }
        Token::CodeBlock { text, language } if self.scroll_code_blocks => {
          let (indent, markers, text_end) = item_block(ui, tokens, text_start, i, font, style);
          let had_content = has_content(&tokens[text_start..text_end]);
          self.flush_text_range(ui, tokens, font, color, text_start, text_end, style, revision, out);
          before_block(had_content, ui);
          let block_sz_id = self.id.with(("block_sz", i));
          if try_cull_block(ui, out, block_sz_id, revision, i, || hash_block(&tokens[i], style, font)) {
            i += 1;
            text_start = i;
            after_block(&mut i, &mut text_start, end, ui);
            continue;
          }
          probe::count!(BlockRendered);
          if let Some(markers) = markers {
            // The row of the markers ends at the bottom of the first line of code, as in the galley.
            let code_row = ui.fonts_mut(|f| f.row_height(&FontId::monospace(code_font_size)));
            let offset = style.code_block.padding[1] + code_row - body_line_height(ui, font, style);
            self.show_markers_beside_block(ui, tokens, font, color, markers, i, offset, style, revision, out);
          }
          let before = ui.available_rect_before_wrap().min;
          let show = |ui: &mut Ui| {
            render_code_block(
              ui,
              self.id.with(("code_block", i)),
              text,
              language.as_deref(),
              self.code_block_buttons,
              self.code_block_buttons_on_hover,
              self.shrink_code_blocks,
              self.code_block_min_width,
              self.selectable && self.interactable,
              style,
              code_font_size,
              self.code_theme_arg(),
            )
          };
          let rect = if let Some(indent) = indent {
            let mut block_rect = ui.available_rect_before_wrap();
            block_rect.min.x += indent;
            ui.scope_builder(UiBuilder::new().max_rect(block_rect), show).inner
          } else {
            show(ui)
          };
          out.add(rect);
          let hash = || hash_block(&tokens[i], style, font);
          cache_block_size(ui, block_sz_id, revision, i, hash, before, rect, Vec::new());
          i += 1;
          text_start = i;
          after_block(&mut i, &mut text_start, end, ui);
        }
        Token::Image { alt, url, title, width, height, link } => {
          let had_content = has_content(&tokens[text_start..i]);
          self.flush_text_range(ui, tokens, font, color, text_start, i, style, revision, out);
          before_block(had_content, ui);
          let block_sz_id = self.id.with(("block_sz", i));
          if try_cull_block(ui, out, block_sz_id, revision, i, || hash_block(&tokens[i], style, font)) {
            i += 1;
            text_start = i;
            after_block(&mut i, &mut text_start, end, ui);
            continue;
          }
          probe::count!(BlockRendered);
          let before = ui.available_rect_before_wrap().min;
          let load = crate::image::image_load(self.link_handler, url);
          let mut loading = Vec::new();
          let rect = if load == ImageLoad::Load {
            // An image without a size shows at the size of its texture, as in a browser, and a smaller square while it
            // loads. An image that fails to load shows its alt text.
            let max_width = ui.available_width();
            let image = if width.is_some() || height.is_some() || !crate::image::failed_to_load(ui, url, max_width) {
              let (size, image_loads) = crate::image::image_size(ui, url, *width, *height, max_width);
              if image_loads {
                loading.push((url.to_string(), max_width));
              }
              crate::image::sized_image(ui, url, alt, size)
            } else {
              crate::image::failed_image(ui, url, alt, max_width)
            };
            let (response, clicked) = crate::image::add_image(
              ui,
              image,
              alt,
              title.as_deref(),
              link.as_deref(),
              self.link_handler,
              self.interactable,
            );
            out.link_clicked |= clicked;
            response.rect
          } else if load == ImageLoad::Text && link.is_none() {
            // The handler shows the image as text: no link, and no other method of the handler sees the URL.
            self.image_text(ui, font, color, alt, url)
          } else {
            // Without the `images` feature, or when the link handler does not load the image, the image is a link.
            // An image in a link is part of the link, also for `ImageLoad::Text`.
            self.image_link(ui, out, font, alt, url, title.as_deref(), link.as_deref())
          };
          out.add(rect);
          let hash = || hash_block(&tokens[i], style, font);
          cache_block_size(ui, block_sz_id, revision, i, hash, before, rect, loading);
          i += 1;
          text_start = i;
          after_block(&mut i, &mut text_start, end, ui);
        }
        Token::Link { href, .. }
          if !is_later_link_run(tokens, i) && self.link_handler.is_some_and(|h| h.is_block_widget(href)) =>
        {
          let had_content = has_content(&tokens[text_start..i]);
          self.flush_text_range(ui, tokens, font, color, text_start, i, style, revision, out);
          before_block(had_content, ui);
          // One widget for the whole link, with the text of all its runs.
          let runs = link_runs(&tokens[..end], i);
          let handler = self.link_handler.unwrap();
          if let Some(response) = handler.block_widget(ui, &link_text(tokens, runs.clone()), href) {
            out.add(response.rect);
          }
          i = runs.end() + 1;
          text_start = i;
          after_block(&mut i, &mut text_start, end, ui);
        }
        Token::BlockquoteStart => {
          let (item_indent, markers, text_end) = item_block(ui, tokens, text_start, i, font, style);
          let had_content = has_content(&tokens[text_start..text_end]);
          self.flush_text_range(ui, tokens, font, color, text_start, text_end, style, revision, out);
          before_block(had_content, ui);
          if let Some(markers) = markers {
            self.show_markers_beside_block(ui, tokens, font, color, markers, i, 0.0, style, revision, out);
          }

          // Find the matching BlockquoteEnd.
          let bq_start = i + 1;
          let mut depth = 1u32;
          let mut j = bq_start;
          while j < end && depth > 0 {
            match &tokens[j] {
              Token::BlockquoteStart => depth += 1,
              Token::BlockquoteEnd => depth -= 1,
              _ => {}
            }
            if depth > 0 {
              j += 1;
            }
          }
          let bq_end = j; // index of matching BlockquoteEnd

          // Skip leading newlines inside the blockquote.
          let mut bq_content_start = bq_start;
          while bq_content_start < bq_end && matches!(tokens[bq_content_start], Token::Newline) {
            bq_content_start += 1;
          }

          let indent = style.blockquote.indent_per_depth;
          let mut child_rect = ui.available_rect_before_wrap();
          child_rect.min.x += item_indent.unwrap_or(0.0) + indent;

          let mut child_ui = ui.new_child(UiBuilder::new().id_salt(self.id.with(("bq", i))).max_rect(child_rect));
          self.render_token_range(
            &mut child_ui,
            tokens,
            font,
            color,
            bq_content_start,
            bq_end,
            style,
            code_font_size,
            revision,
            out,
          );

          let bq_stroke =
            Stroke::new(style.blockquote.stroke_width, ui.visuals().widgets.noninteractive.bg_stroke.color);
          let line_x = child_rect.min.x - indent * 0.5;
          let top = child_rect.min.y;
          let bottom = child_ui.min_rect().bottom();
          ui.painter().line_segment([pos2(line_x, top), pos2(line_x, bottom)], bq_stroke);

          // Advance parent UI past the child content.
          let child_min_rect = child_ui.min_rect();
          let response = ui.allocate_rect(child_min_rect, Sense::hover());
          // The bar is in the indent, which the label does not allocate.
          out.add(Rect::from_min_max(pos2(child_rect.min.x - indent, top), response.rect.max));

          i = bq_end + 1; // skip past BlockquoteEnd
          text_start = i;
          after_block(&mut i, &mut text_start, end, ui);
        }
        Token::BlockquoteEnd => {
          self.flush_text_range(ui, tokens, font, color, text_start, i, style, revision, out);
          i += 1;
          text_start = i;
        }
        _ => {
          i += 1;
        }
      }
    }

    // Flush remaining text.
    self.flush_text_range(ui, tokens, font, color, text_start, end, style, revision, out);
  }

  /// Show the list markers `start..end`, the markers of an item that starts with a block, left of the block, `offset`
  /// below its top. The markers take no space, so the block below them gives the height.
  #[allow(clippy::too_many_arguments)]
  fn show_markers_beside_block(
    &self,
    ui: &mut Ui,
    tokens: &[Token<'_>],
    font: &FontId,
    color: Color32,
    start: usize,
    end: usize,
    offset: f32,
    style: &MarkdownStyle,
    revision: Revision,
    out: &mut Rendered,
  ) {
    let mut rect = ui.available_rect_before_wrap();
    rect.min.y += offset;
    let mut marker_ui = ui.new_child(UiBuilder::new().id_salt(self.id.with(("markers", start))).max_rect(rect));
    self.flush_text_range(&mut marker_ui, tokens, font, color, start, end, style, revision, out);
  }

  /// Show an image that the label does not load as a link with the text of [`crate::image::image_link_text`], and
  /// return its rect. The link goes where [`crate::image::image_link_target`] says.
  #[allow(clippy::too_many_arguments)]
  fn image_link(
    &self,
    ui: &mut Ui,
    out: &mut Rendered,
    font: &FontId,
    alt: &str,
    url: &str,
    title: Option<&str>,
    link: Option<&crate::types::ImageLink<'_>>,
  ) -> Rect {
    let text = crate::image::image_link_text(alt, url, link);
    let rich_text = egui::RichText::new(text).font(font.clone());
    if self.interactable {
      let (href, title, handler) = crate::image::image_link_target(url, title, link, self.link_handler);
      let mut response = ui.link(rich_text);
      let rect = response.rect;
      if let Some(tooltip) = crate::layout::link_tooltip(ui, handler, href, title) {
        response = response.on_hover_text_at_pointer(tooltip);
      }
      let clicked = crate::link::link_clicked(&response);
      if clicked {
        crate::layout::open_link(ui, &response, handler, text, href);
      }
      out.link_clicked |= clicked;
      rect
    } else {
      // A label that is not interactable shows the link in the color of a link, with no hover and no click,
      // as a link in the text.
      let label = egui::Label::new(rich_text.color(ui.visuals().hyperlink_color));
      ui.add(label.sense(Sense::hover()).selectable(false)).rect
    }
  }

  /// Show an image that the label does not load, for [`ImageLoad::Text`], as plain text, and return its rect: its alt
  /// text, or its URL when the alt text is empty. The text has no hover and no click, and does not reach the link
  /// handler.
  fn image_text(&self, ui: &mut Ui, font: &FontId, color: Color32, alt: &str, url: &str) -> Rect {
    let text = crate::image::image_link_text(alt, url, None);
    let label = egui::Label::new(egui::RichText::new(text).font(font.clone()).color(color));
    ui.add(label.sense(Sense::hover()).selectable(false)).rect
  }

  /// Render the tokens `start..end`, which hold no block, as one galley.
  #[allow(clippy::too_many_arguments)]
  fn flush_text_range(
    &self,
    ui: &mut Ui,
    tokens: &[Token<'_>],
    font: &FontId,
    color: Color32,
    start: usize,
    end: usize,
    style: &MarkdownStyle,
    revision: Revision,
    out: &mut Rendered,
  ) {
    if start >= end {
      return;
    }
    // A range of newlines, empty texts and quote markers has no text.
    if tokens[start..end].iter().all(|t| is_blank(t) || matches!(t, Token::BlockquoteStart | Token::BlockquoteEnd)) {
      return;
    }

    // Leave out the newlines at the end. `render_token_range` adds the space between blocks.
    let mut trimmed_end = end;
    while trimmed_end > start && matches!(tokens[trimmed_end - 1], Token::Newline) {
      trimmed_end -= 1;
    }
    if trimmed_end <= start {
      return;
    }

    let token_slice = &tokens[start..trimmed_end];
    let apply_map_job = end == tokens.len();
    let wrap = self.resolve_wrap(ui);
    let max_width = wrap.max_width;
    let cache_id = self.id.with(("flush", start));
    // The text of a label that does not hug its content takes the available width in `show`, and the width of the
    // text in `calculate_size`, so each keeps its own size.
    let hugs = self.hug_content || !ui.is_visible();
    let size_cache_id = self.id.with(("flush_sz", start, hugs));
    // While the revision vouches for the tokens of the range, the cached entry knows their hash, and
    // hashing them again on every frame would make each frame cost O(document).
    let cached = ui.data(|d| d.get_temp::<CachedFlushRange>(cache_id));
    let ctx_hash = match &cached {
      Some(cached) if cached.end == trimmed_end && revision.unchanged(cached.generation, cached.frame_key, end) => {
        cached.ctx_hash
      }
      _ => {
        probe::count!(RangeHash);
        hash_flush_context(token_slice, revision.frame_key)
      }
    };
    let (generation, frame_key) = (revision.generation, revision.frame_key);

    // A range outside the view gets no layout and no paint. Its measured size, unlike its layout, is valid
    // only at the width and the break flag of the measure.
    let measured_at = (ctx_hash, max_width, wrap.break_anywhere);
    if let Some((cached_at, cached_size)) = ui.data(|d| d.get_temp::<((u64, f32, bool), Vec2)>(size_cache_id)) {
      if cached_at == measured_at {
        let est_rect = Rect::from_min_size(ui.available_rect_before_wrap().min, cached_size);
        if !ui.is_rect_visible(est_rect) {
          probe::count!(RangeCulled);
          out.add(ui.allocate_space(cached_size).1);
          return;
        }
      }
    }

    if let Some(cached) = cached {
      if cached.ctx_hash == ctx_hash {
        probe::count!(RangeHit);
        if (cached.generation, cached.frame_key, cached.end) != (generation, frame_key, trimmed_end) {
          let updated = CachedFlushRange { generation, frame_key, end: trimmed_end, ..cached.clone() };
          ui.data_mut(|d| d.insert_temp(cache_id, updated));
        }
        let size = self.render_galley(
          ui,
          &cached.tokens,
          cached.layout.job.clone(),
          &cached.layout.section_to_token,
          &cached.layout.code_block_spans,
          &cached.layout.code_block_info,
          &cached.layout.hr_positions,
          &cached.layout.task_boxes,
          &cached.layout.inline_widget_spans,
          color,
          style,
          apply_map_job,
          out,
        );
        ui.data_mut(|d| d.insert_temp(size_cache_id, (measured_at, size)));
        return;
      }
    }

    let code_theme = self.code_theme_arg();
    probe::count!(RangeMiss);
    let layout = {
      probe::scope!("md::build_layout");
      // A range on the segmented path has no row limit.
      build_layout(
        ui,
        token_slice,
        font.clone(),
        color,
        None,
        wrap.max_width,
        wrap.break_anywhere,
        self.link_handler,
        false,
        style,
        code_theme,
      )
    };
    debug_assert!(layout.segment_breaks.is_empty());
    let owned = Arc::new(tokens_to_owned(token_slice));
    let layout = Arc::new(layout);
    ui.data_mut(|d| {
      d.insert_temp(
        cache_id,
        CachedFlushRange {
          generation,
          frame_key,
          end: trimmed_end,
          ctx_hash,
          layout: Arc::clone(&layout),
          tokens: Arc::clone(&owned),
        },
      )
    });
    let size = self.render_galley(
      ui,
      token_slice,
      layout.job.clone(),
      &layout.section_to_token,
      &layout.code_block_spans,
      &layout.code_block_info,
      &layout.hr_positions,
      &layout.task_boxes,
      &layout.inline_widget_spans,
      color,
      style,
      apply_map_job,
      out,
    );
    ui.data_mut(|d| d.insert_temp(size_cache_id, (measured_at, size)));
  }

  #[allow(clippy::too_many_arguments)]
  fn render_galley(
    &self,
    ui: &mut Ui,
    tokens: &[Token<'_>],
    job: LayoutJob,
    section_to_token: &[usize],
    code_block_spans: &[(usize, usize)],
    code_block_info: &[(String, String)],
    hr_positions: &[usize],
    task_boxes: &[(usize, bool, f32)],
    inline_widget_spans: &[(usize, usize, usize, FontId)],
    color: Color32,
    style: &MarkdownStyle,
    apply_map_job: bool,
    out: &mut Rendered,
  ) -> Vec2 {
    let wrap = self.resolve_wrap(ui);
    let mut job = job;
    Self::apply_live_wrap(&wrap, &mut job);
    let mut mapped_sections = None;
    let mut built = Vec::new();
    if apply_map_job {
      if let Some(map_job) = &self.map_job {
        built = job.sections.iter().map(|section| (section.byte_range.as_usize(), section.format.color)).collect();
        job = map_job(ui.ctx(), job);
        mapped_sections = Some(tokens_of_sections(&built, section_to_token, &job.sections));
      }
    }
    let section_to_token = mapped_sections.as_deref().unwrap_or(section_to_token);
    probe::count!(GalleyShaped);
    let galley = {
      probe::scope!("md::shape");
      ui.fonts_mut(|f| f.layout_job(job))
    };
    probe::scope!("md::paint");
    // A rule or an inline widget paints over the galley, so it shows only after the text before it shows.
    let shown = |char_index: usize| built.is_empty() || shown_after_map(&galley.job, &built, char_index);
    let hr_positions: Vec<usize> = hr_positions.iter().copied().filter(|&at| shown(at)).collect();
    let hr_positions = hr_positions.as_slice();
    let task_boxes: Vec<_> = task_boxes.iter().copied().filter(|&(at, ..)| shown(at)).collect();
    let painted_widget_spans: Vec<_> = inline_widget_spans.iter().filter(|&&(at, ..)| shown(at)).cloned().collect();
    let mut code_block_rects = paint::compute_code_block_rects(code_block_spans, &galley);
    let available_width = ui.available_width();
    // The code block backgrounds and the rules span the allocated width. So a label that fills the available
    // width allocates all of it, and does not paint outside its rect. A label that hugs its content paints
    // them at the width of the galley.
    let mut size = galley.size();
    // The hidden text stays in the layout, so a line does not reflow when the next glyph shows. The allocation
    // stops at the last row that shows. A scroll that follows the bottom then moves only for text that shows.
    if let Some(height) = shown_height(&galley, &built) {
      size.y = height;
    }
    // An invisible Ui, such as the one calculate_size measures in, sizes the text to its content, so the
    // measured width is the width of the text and not the width the label would claim.
    let hug_content = self.hug_content || !ui.is_visible();
    if !hug_content && wrap.mode != TextWrapMode::Extend {
      size.x = size.x.max(available_width);
    }
    let padding = &style.code_block.padding;
    // The label is wide enough for the right padding of each code block, but not wider than the wrap width.
    let code_right = code_block_rects.iter().map(|r| r.max.x + padding[2]).fold(0.0, f32::max);
    size.x = size.x.max(code_right.min(wrap.max_width));
    let decoration_width = if hug_content { size.x } else { available_width };
    // The background of a code block starts at the pad space that starts each row, because the layout puts
    // the left padding after that space. It ends at the right edge of the label, as the frame of a scrolling
    // code block does. It goes past the rows of the block by the top and the bottom padding.
    for r in &mut code_block_rects {
      *r = Rect::from_min_max(pos2(r.min.x, r.min.y - padding[1]), pos2(size.x, r.max.y + padding[3]));
    }
    // In the galley, a blank row above and below a code block holds that padding. A block at the top or at the
    // bottom of the galley has no blank row there, so the label allocates the padding, as a `Frame` allocates
    // its inner margin.
    let pad_top = if code_block_rects.iter().any(|r| r.min.y < 0.0) { padding[1] } else { 0.0 };
    let pad_bottom = if code_block_rects.iter().any(|r| r.max.y > size.y) { padding[3] } else { 0.0 };
    size.y += pad_top + pad_bottom;
    let galley_offset = egui::epaint::vec2(0.0, pad_top);

    // An invisible Ui, such as the one calculate_size measures in, gets no hover, click or selection.
    if !self.interactable || !ui.is_visible() {
      let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
      let galley_pos = rect.min + galley_offset;
      set_label_widget_info(ui, &response, &galley);
      out.add_text(response);
      paint_decorations(ui, hr_positions, &galley, &code_block_rects, galley_pos, decoration_width, style);
      ui.painter().galley(galley_pos, galley.clone(), color);
      paint::paint_task_boxes(ui, &task_boxes, &galley, galley_pos);
      if let Some(handler) = self.link_handler {
        paint_inline_widgets(ui, handler, tokens, &painted_widget_spans, &galley, galley_pos);
      }
      return size;
    }

    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let galley_pos = rect.min + galley_offset;
    set_label_widget_info(ui, &response, &galley);
    paint_decorations(ui, hr_positions, &galley, &code_block_rects, galley_pos, decoration_width, style);

    if self.selectable {
      LabelSelectionState::label_text_selection(ui, &response, galley_pos, galley.clone(), color, Stroke::NONE);
    } else {
      ui.painter().galley(galley_pos, galley.clone(), color);
    }
    // The label paints the boxes after the selection background, so that the selection does not hide them.
    paint::paint_task_boxes(ui, &task_boxes, &galley, galley_pos);

    if let Some(button_fn) = self.code_block_buttons {
      render_code_block_buttons(
        ui,
        self.id,
        button_fn,
        self.code_block_buttons_on_hover,
        &code_block_rects,
        code_block_info,
        galley_pos,
      );
    }

    if let Some(handler) = self.link_handler {
      paint_inline_widgets(ui, handler, tokens, &painted_widget_spans, &galley, galley_pos);
    }

    let hovered_section =
      self.handle_hover(ui, tokens, &galley, section_to_token, inline_widget_spans, &response, galley_pos, color);

    if self.interactable && crate::link::link_clicked(&response) {
      out.link_clicked |= self.handle_click(ui, &response, tokens, section_to_token, hovered_section);
    }
    out.add_text(response);
    size
  }

  #[allow(clippy::too_many_arguments)]
  fn handle_hover(
    &self,
    ui: &mut Ui,
    tokens: &[Token<'_>],
    galley: &Arc<Galley>,
    section_to_token: &[usize],
    inline_widget_spans: &[(usize, usize, usize, FontId)],
    response: &Response,
    galley_pos: Pos2,
    _color: Color32,
  ) -> Option<u32> {
    if !self.interactable || !response.hovered() {
      return None;
    }

    let current_transform = ui.ctx().layer_transform_to_global(ui.layer_id());
    let transformed_pointer_pos = ui.input(|i| {
      i.pointer.latest_pos().map(|raw_pos| {
        if let Some(transform) = current_transform {
          transform.inverse() * raw_pos
        } else {
          raw_pos
        }
      })
    });

    let pos_in_galley = transformed_pointer_pos.map(|pos| pos - galley_pos.to_vec2())?;
    let glyph_index = cursor_from_pos(galley, pos_in_galley)?;
    let index_to_section = |index: u32| -> Option<u32> { section_for_char(&galley.job, index) };

    let section_index = index_to_section(glyph_index)?;
    let token_index = section_to_token.get(section_index as usize).copied();
    let token = token_index.and_then(|idx| tokens.get(idx));

    // An inline widget gets the pointing hand, but no underline and no tooltip.
    let is_inline_widget =
      token_index.is_some_and(|ti| inline_widget_spans.iter().any(|&(_, _, span_ti, _)| span_ti == ti));

    if is_inline_widget {
      ui.output_mut(|out| out.cursor_icon = CursorIcon::PointingHand);
      return Some(section_index);
    }

    let Some(Token::Link { href, title, .. }) = token else { return Some(section_index) };
    let link_style = self.link_handler.and_then(|handler| handler.link_style(href));
    let underline = link_style.as_ref().is_none_or(|style| style.underline);
    if underline {
      let link_color = link_style.and_then(|style| style.color).unwrap_or(ui.visuals().hyperlink_color);
      let stroke = Stroke::new(1.0_f32, link_color);
      // The characters of the link: the sections of all its runs, and each section that `layout_link` appends.
      let link = link_runs(tokens, token_index.unwrap());
      let mut chars: Option<(u32, u32)> = None;
      let mut sec_start_char = 0u32;
      for (sec_idx, &tok_idx) in section_to_token.iter().enumerate() {
        let section = &galley.job.sections[sec_idx];
        let sec_char_count = galley.job.text[section.byte_range.as_usize()].chars().count() as u32;
        let start_char = sec_start_char;
        sec_start_char += sec_char_count;
        if link.contains(&tok_idx) && sec_char_count > 0 {
          let end_char = start_char + sec_char_count;
          chars = Some(chars.map_or((start_char, end_char), |(start, _)| (start, end_char)));
        }
      }
      // One line on each row of the link, from its first glyph to its last on the row.
      if let Some((start_char, end_char)) = chars {
        if let (Some((sg, sr)), Some((eg, er))) =
          (glyph_at_index(galley, start_char), glyph_at_index(galley, end_char.saturating_sub(1)))
        {
          for row_index in sr..=er {
            let row = &galley.rows[row_index as usize];
            let row_sg = if row_index == sr { Some(sg) } else { row.glyphs.first() };
            let row_eg = if row_index == er { Some(eg) } else { last_non_whitespace_glyph(row) };
            if let Some((sg, eg)) = row_sg.zip(row_eg) {
              // The row is as tall as the markdown line height, which can be taller than the font. So the
              // underline goes half way into the descent of the font, and not at the bottom of the row.
              let descent = sg.font_height - sg.font_ascent;
              let y = ui.painter().round_to_pixel_center(galley_pos.y + row.pos.y + sg.pos.y + descent * 0.5);
              let x = galley_pos.x;
              let (min_x, max_x) = (glyph_x(row, sg).min, glyph_x(row, eg).max);
              ui.painter().line_segment([pos2(x + min_x, y), pos2(x + max_x, y)], stroke);
            }
          }
        }
      }
    }
    ui.output_mut(|out| out.cursor_icon = CursorIcon::PointingHand);

    if let Some(tooltip) = crate::layout::link_tooltip(ui, self.link_handler, href, title.as_deref()) {
      response.clone().on_hover_text_at_pointer(tooltip);
    }

    Some(section_index)
  }

  /// Open the link under a click. Returns true when the click is on a link.
  ///
  /// A healed link has an empty href until its URL arrives, and a click on it opens nothing.
  fn handle_click(
    &self,
    ui: &mut Ui,
    response: &Response,
    tokens: &[Token<'_>],
    section_to_token: &[usize],
    hovered_section: Option<u32>,
  ) -> bool {
    let section_index = match hovered_section {
      Some(s) => s,
      None => return false,
    };
    let token_index = section_to_token.get(section_index as usize).copied();
    let token = token_index.and_then(|idx| tokens.get(idx));

    let (Some(token_index), Some(Token::Link { href, .. })) = (token_index, token) else { return false };
    let text = link_text(tokens, link_runs(tokens, token_index));
    crate::layout::open_link(ui, response, self.link_handler, &text, href);
    true
  }
}

/// Whether `token` adds nothing to the text: a newline, or the empty text that the parser puts between two links
/// next to each other.
fn is_blank(token: &Token<'_>) -> bool {
  match token {
    Token::Newline => true,
    Token::Text { text, .. } => text.is_empty(),
    _ => false,
  }
}

/// Whether `tokens`, the text before a block, show anything, so that the block has the space between two blocks
/// above it.
fn has_content(tokens: &[Token<'_>]) -> bool {
  !tokens.iter().all(is_blank)
}

/// Where the block `tokens[block]`, a code block or a quote after the text that starts at `text_start`, goes in a
/// list item: the x of the item text, the start of the markers that show left of the block, and the end of the text
/// before the block.
///
/// The marker before the block gives the x: the empty marker that the parser puts before a later block of an item,
/// which is not text, so the text before the block ends before it, or the markers of an item that starts with the
/// block, which show on the row of its first line, so the text ends before them.
fn item_block(
  ui: &Ui,
  tokens: &[Token<'_>],
  text_start: usize,
  block: usize,
  font: &FontId,
  style: &MarkdownStyle,
) -> (Option<f32>, Option<usize>, usize) {
  let previous = block.checked_sub(1).filter(|&p| p >= text_start).map(|p| &tokens[p]);
  let indent = item_block_indent(ui, previous, font, 0, style);
  let markers = markers_before_block(tokens, text_start, block);
  let text_end = markers.or(indent.map(|_| block - 1)).unwrap_or(block);
  (indent, markers, text_end)
}

/// The start of the list markers right before the block `tokens[block]`, after `start`, when the last of them has
/// text: the markers of an item that starts with the block, as in `- > quote`. `None` when no such marker is there,
/// as before the empty marker that the parser puts before a later block of an item.
fn markers_before_block(tokens: &[Token<'_>], start: usize, block: usize) -> Option<usize> {
  let first = (start..block).rev().take_while(|&at| tokens[at].is_list_marker()).last()?;
  (!tokens[block - 1].text().is_empty()).then_some(first)
}

/// The token of each section in `sections`, after a `map_job` rewrote the sections that the layout built.
///
/// `section_to_token` holds one token for each section in `built`. A map can split a section, so an index into
/// `sections` is not an index into `section_to_token`. Each section takes the token of the built section that
/// holds its first byte. A section that starts after the built text takes `usize::MAX`, which names no token.
fn tokens_of_sections(
  built: &[(std::ops::Range<usize>, Color32)],
  section_to_token: &[usize],
  sections: &[egui::text::LayoutSection],
) -> Vec<usize> {
  sections
    .iter()
    .map(|section| {
      let start = section.byte_range.start.0;
      let index = built.partition_point(|(range, _)| range.end <= start);
      built
        .get(index)
        .filter(|(range, _)| range.start <= start)
        .and_then(|_| section_to_token.get(index).copied())
        .unwrap_or(usize::MAX)
    })
    .collect()
}

/// Whether the character before `char_index` shows after a `map_job`. The map hides a character when it sets
/// the color alpha to 0 and the built job gave that character a color that shows. A placeholder at character 0
/// has no character before it, so it shows.
fn shown_after_map(job: &LayoutJob, built: &[(std::ops::Range<usize>, Color32)], char_index: usize) -> bool {
  let Some(before) = char_index.checked_sub(1) else { return true };
  let Some((byte, _)) = job.text.char_indices().nth(before) else { return true };
  let mapped_alpha = job.sections.iter().find(|s| s.byte_range.as_usize().contains(&byte)).map(|s| s.format.color.a());
  let built_alpha = built.iter().find(|(range, _)| range.contains(&byte)).map(|(_, color)| color.a());
  !(mapped_alpha == Some(0) && built_alpha != Some(0))
}

/// The height down to the bottom of the row that holds the last character that shows, when a `map_job` hides
/// the end of the text. `None` when every character shows.
///
/// A reveal hides a suffix, so the first hidden character ends what shows. A map that hides text in the middle
/// would get a height that is too small.
fn shown_height(galley: &Galley, built: &[(std::ops::Range<usize>, Color32)]) -> Option<f32> {
  let job = &galley.job;
  let hidden = job.sections.iter().find(|section| {
    let start = section.byte_range.start.0;
    let built_alpha = built.iter().find(|(range, _)| range.contains(&start)).map(|(_, color)| color.a());
    !section.byte_range.is_empty() && section.format.color.a() == 0 && built_alpha.is_some_and(|alpha| alpha != 0)
  })?;
  let first_hidden = job.text[..hidden.byte_range.start.0].chars().count();
  let Some(last_shown) = first_hidden.checked_sub(1) else { return Some(0.0) };
  let cursor = CCursor { index: CharIndex(last_shown), prefer_next_row: true };
  Some(galley.pos_from_cursor(cursor).max.y.min(galley.size().y))
}

fn paint_decorations(
  ui: &Ui,
  hr_positions: &[usize],
  galley: &Arc<Galley>,
  code_block_rects: &[Rect],
  origin: Pos2,
  available_width: f32,
  style: &MarkdownStyle,
) {
  for bg_rect in code_block_rects {
    paint::paint_code_block_rect(ui, bg_rect.translate(origin.to_vec2()), &style.code_block);
  }
  paint::paint_horizontal_rules(ui, hr_positions, galley, origin, available_width, &style.horizontal_rule);
}

fn render_code_block_buttons(
  ui: &mut Ui,
  id: Id,
  button_fn: &dyn Fn(&mut Ui, &str, &str),
  on_hover: bool,
  code_block_rects: &[Rect],
  code_block_info: &[(String, String)],
  galley_pos: Pos2,
) {
  for (index, (bg_rect, (code_text, lang))) in code_block_rects.iter().zip(code_block_info.iter()).enumerate() {
    let bg_rect = bg_rect.translate(galley_pos.to_vec2());

    let header_rect = Rect::from_min_max(pos2(bg_rect.min.x, bg_rect.min.y), pos2(bg_rect.max.x, bg_rect.min.y + 24.0));
    let mut child_ui =
      ui.new_child(UiBuilder::new().max_rect(header_rect).layout(Layout::right_to_left(Align::Center)));
    child_ui.multiply_opacity(code_block_buttons_opacity(
      ui,
      id.with(("code_block_buttons", index)),
      bg_rect,
      on_hover,
    ));
    button_fn(&mut child_ui, code_text, lang);
  }
}

/// The opacity of the buttons of the code block in `rect`: `1.0` without `on_hover`, else animated in while the
/// pointer is over the code block.
fn code_block_buttons_opacity(ui: &Ui, id: Id, rect: Rect, on_hover: bool) -> f32 {
  if on_hover {
    ui.ctx().animate_bool_responsive(id, ui.rect_contains_pointer(rect))
  } else {
    1.0
  }
}

/// Paint inline widgets over their transparent placeholder regions.
fn paint_inline_widgets(
  ui: &mut Ui,
  handler: &dyn LinkHandler,
  tokens: &[Token<'_>],
  spans: &[(usize, usize, usize, FontId)],
  galley: &Arc<Galley>,
  origin: Pos2,
) {
  for (start_char, end_char, token_index, font) in spans {
    // The widget shows the whole link, whose first run is the token of the widget.
    let href = match tokens.get(*token_index) {
      Some(Token::Link { href, .. }) => href.as_ref(),
      _ => continue,
    };
    let text = link_text(tokens, link_runs(tokens, *token_index));

    let rows = inline_widget_rows(galley, origin, *start_char..*end_char);
    if rows.is_empty() {
      continue;
    }
    // A child that does not allocate: the widget paints over the galley, and the cached size of a range that the
    // label culls is the size of the galley. `ui.push_id` would allocate an empty rect, and its item spacing.
    let mut child = ui.new_child(UiBuilder::new().id_salt(token_index));
    handler.paint_inline_widget(&mut child, &text, href, font, &rows);
  }
}

/// The rows that the characters `chars` of `galley` occupy, with `origin` as the position of the galley.
pub(crate) fn inline_widget_rows(galley: &Galley, origin: Pos2, chars: std::ops::Range<usize>) -> Vec<InlineWidgetRow> {
  let mut rows = Vec::new();
  let mut row_start = 0;
  for row in &galley.rows {
    let row_chars = row_start..row_start + row.glyphs.len();
    row_start += row.char_count_including_newline().0;
    let start = chars.start.max(row_chars.start);
    let end = chars.end.min(row_chars.end);
    if start >= end {
      continue;
    }
    let first = &row.glyphs[start - row_chars.start];
    let last = &row.glyphs[end - 1 - row_chars.start];
    let rect =
      Rect::from_min_max(pos2(glyph_x(row, first).min, row.min_y()), pos2(glyph_x(row, last).max, row.max_y()));
    rows
      .push(InlineWidgetRow { rect: rect.translate(origin.to_vec2()), chars: start - chars.start..end - chars.start });
  }
  rows
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn render_code_block(
  ui: &mut Ui,
  id: Id,
  text: &pulldown_cmark::CowStr<'_>,
  language: Option<&str>,
  code_block_buttons: Option<&dyn Fn(&mut Ui, &str, &str)>,
  buttons_on_hover: bool,
  shrink_to_content: bool,
  min_width: Option<f32>,
  selectable: bool,
  style: &MarkdownStyle,
  code_font_size: f32,
  code_theme: CodeThemeArg<'_>,
) -> Rect {
  let lang = language.unwrap_or(style.default_code_language.as_str());
  let cache_id = id.with("code_galley");

  #[cfg(feature = "syntax_highlighting")]
  let galley = {
    let identity_hash = hash_code_block_identity(
      ui,
      lang,
      code_font_size,
      ui.visuals().dark_mode,
      ui.ctx().pixels_per_point(),
      code_theme,
      fonts_epoch(ui.ctx()),
    );
    let cached = ui.data(|d| d.get_temp::<StreamingCodeCache>(cache_id));
    let updated = scrolling_code_galley(ui, text.as_ref(), lang, code_font_size, identity_hash, code_theme, cached);
    let galley = Arc::clone(&updated.galley);
    ui.data_mut(|d| d.insert_temp(cache_id, updated));
    galley
  };

  #[cfg(not(feature = "syntax_highlighting"))]
  let galley = {
    let ctx_hash = hash_code_block_context(
      text.as_ref(),
      lang,
      code_font_size,
      &crate::layout::plain_code_theme(ui.style()),
      crate::layout::plain_code_color(ui.visuals()),
      ui.ctx().pixels_per_point(),
      fonts_epoch(ui.ctx()),
    );
    match ui.data(|d| d.get_temp::<CachedCodeBlock>(cache_id)) {
      Some(cached) if cached.ctx_hash == ctx_hash => cached.galley,
      _ => {
        let galley = build_code_block_galley(ui, text.as_ref(), lang, code_font_size, code_theme);
        ui.data_mut(|d| {
          d.insert_temp(cache_id, CachedCodeBlock { ctx_hash, galley: Arc::clone(&galley) });
        });
        galley
      }
    }
  };

  let galley_width = galley.size().x;
  let galley_height = galley.size().y;
  let stroke = Stroke::new(style.code_block.stroke_width, ui.visuals().widgets.noninteractive.bg_stroke.color);

  let p = &style.code_block.padding;
  let frame = egui::Frame::NONE
    .fill(ui.visuals().code.bg_color)
    .stroke(stroke)
    .corner_radius(ui.visuals().code.corner_radius)
    .inner_margin(egui::Margin { left: p[0] as i8, top: p[1] as i8, right: p[2] as i8, bottom: p[3] as i8 });

  let frame_response = frame.show(ui, |ui| {
    if !shrink_to_content {
      ui.set_min_width(ui.available_width());
    } else if let Some(width) = min_width {
      // `width` includes the margins of the frame, and this `Ui` is inside them.
      ui.set_min_width((width - p[0] - p[2]).min(ui.available_width()));
    }
    egui::ScrollArea::horizontal().id_salt(id).show(ui, |ui| {
      let sense = if selectable { Sense::click_and_drag() } else { Sense::hover() };
      let (rect, response) = ui.allocate_exact_size(egui::epaint::vec2(galley_width, galley_height), sense);
      set_label_widget_info(ui, &response, &galley);
      let color = ui.visuals().text_color();
      if selectable {
        LabelSelectionState::label_text_selection(ui, &response, rect.min, galley, color, Stroke::NONE);
      } else {
        ui.painter().galley(rect.min, galley, color);
      }
    });
  });

  // The buttons are in a right-to-left `Ui` over the top of the frame.
  let border = frame_response.response.rect;
  if let Some(button_fn) = code_block_buttons {
    let header_rect = Rect::from_min_max(pos2(border.min.x, border.min.y), pos2(border.max.x, border.min.y + 24.0));
    let mut child_ui =
      ui.new_child(UiBuilder::new().max_rect(header_rect).layout(Layout::right_to_left(Align::Center)));
    child_ui.multiply_opacity(code_block_buttons_opacity(ui, id.with("buttons"), border, buttons_on_hover));
    child_ui.add_space(4.0);
    button_fn(&mut child_ui, text, lang);
  }
  frame_response.response.rect
}

#[cfg(not(feature = "syntax_highlighting"))]
fn build_code_block_galley(
  ui: &mut Ui,
  text: &str,
  lang: &str,
  code_font_size: f32,
  code_theme: CodeThemeArg<'_>,
) -> Arc<Galley> {
  let padded_text = crate::layout::pad_code_body(text);
  let mut job = highlight_code(ui, &padded_text, lang, code_font_size, code_theme);
  job.wrap.max_width = f32::INFINITY;
  ui.fonts_mut(|f| f.layout_job(job))
}

/// Expose the text of `galley` to screen readers and other accessibility tools, the way [`egui::Label`] does.
fn set_label_widget_info(ui: &Ui, response: &Response, galley: &Galley) {
  response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, ui.is_enabled(), galley.text()));
}

/// The index of the character under `pos` in `galley`, or `None` when `pos` is not on a glyph.
///
/// The label does not use `Galley::cursor_from_pos`, because of egui#5796.
pub fn cursor_from_pos(galley: &Galley, pos: Pos2) -> Option<u32> {
  if !galley.rect.contains(pos) {
    return None;
  }
  let mut index = 0;
  for row in &galley.rows {
    let is_pos_within_row = row.min_y() <= pos.y && pos.y <= row.max_y();
    if is_pos_within_row {
      if let Some(column) = column_at_x(row, pos.x) {
        return Some(index + column as u32);
      }
    }
    index += row.char_count_including_newline().0 as u32;
  }
  None
}

/// The index of the glyph on `row` under `x`, or `None` when `x` is before the first glyph or after the last.
///
/// egui rounds the x of each glyph to a pixel but not its width, so two glyphs can leave a gap of up to a pixel
/// between them, or overlap. An `x` in a gap is on the glyph before it, so that a glyph reaches to the start of
/// the next one. Where a glyph overlaps a space, `x` is on the glyph, which has ink where the space has none, so
/// that a link reaches to the ends of its underline.
fn column_at_x(row: &PlacedRow, x: f32) -> Option<usize> {
  let contains = |glyph: &Glyph| glyph_x(row, glyph).contains(x);
  let on_ink = row.glyphs.iter().position(|glyph| !glyph.chr.is_whitespace() && contains(glyph));
  if let Some(column) = on_ink.or_else(|| row.glyphs.iter().position(contains)) {
    return Some(column);
  }
  let start = row.glyphs.iter().map(|glyph| glyph_x(row, glyph).min).reduce(f32::min)?;
  let end = row.glyphs.iter().map(|glyph| glyph_x(row, glyph).max).reduce(f32::max)?;
  if x < start || end < x {
    return None;
  }
  row.glyphs.iter().rposition(|glyph| glyph_x(row, glyph).min <= x)
}

/// The x range of `glyph` on `row` in its galley, from its left edge to its right edge.
///
/// The x of a glyph is from the start of its row, and the x of the row is in the position of the row. A row
/// that a list item wraps onto starts at the wrap indent of the item.
pub(crate) fn glyph_x(row: &PlacedRow, glyph: &Glyph) -> Rangef {
  let x = row.pos.x + glyph.pos.x;
  Rangef::new(x, x + glyph.advance_width)
}

/// The glyph of the character at `index` in `galley`, and the index of its row.
pub fn glyph_at_index(galley: &Galley, index: u32) -> Option<(&Glyph, u32)> {
  let mut offset = 0;
  for (row_index, row) in galley.rows.iter().enumerate() {
    if index < offset + row.char_count_including_newline().0 as u32 {
      return row.glyphs.get((index - offset) as usize).map(|glyph| (glyph, row_index as u32));
    }
    offset += row.char_count_including_newline().0 as u32;
  }
  None
}

/// The last glyph of `row` that is not whitespace. The label ends a link underline there.
pub fn last_non_whitespace_glyph(row: &Row) -> Option<&Glyph> {
  row.glyphs.iter().rfind(|glyph| !glyph.chr.is_whitespace())
}

#[cfg(test)]
mod tests {
  use super::*;

  /// While the label culls its only scrolling code block, the label keeps the probe of `fonts_epoch` in the egui
  /// galley cache. So the epoch does not change, and the code block does not lay out again when it shows again.
  #[test]
  fn a_culled_code_block_keeps_the_fonts_probe() {
    let ctx = Context::default();
    let text = format!("{}```rust\nfn main() {{}}\n```", "Paragraph.\n\n".repeat(60));
    let frame = |height: f32| {
      let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(500.0, height));
      let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
        let mut child = ui.new_child(UiBuilder::new().max_rect(screen));
        MarkdownLabel::new(Id::NULL.with("md"), &text).scroll_code_blocks(true).show(&mut child);
      });
      output.textures_delta.clear();
      ctx.data(|d| d.get_temp::<FontsEpoch>(fonts_epoch_id(&ctx))).expect("the label used the probe")
    };
    frame(4000.0);
    let shown = frame(4000.0);
    // The code block is below a screen of this height, so the label culls it.
    for _ in 0..3 {
      frame(100.0);
    }
    let shown_again = frame(4000.0);
    assert!(shown_again.pass > shown.pass);
    assert_eq!(shown_again.epoch, shown.epoch, "the probe left the egui galley cache while the code block was culled");
  }

  /// A code block has the size of `TextStyle::Monospace` by default, and follows a change of that size,
  /// also after the label caches its layout. `Some(size)` keeps a fixed size. The blockquote makes the
  /// label lay out each range of text on its own, with its own cache.
  #[test]
  fn code_block_font_size_follows_egui_monospace() {
    for markdown in ["```\nfn main() {}\n```", "> Quote\n\n```\nfn main() {}\n```"] {
      let ctx = Context::default();
      // The size of the code block section in the layout, and the height of the label.
      let run = |style: &MarkdownStyle| {
        let mut result = (0.0, 0.0);
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
          let tokens = crate::parse(markdown).tokens;
          let font = FontId::proportional(13.0);
          let layout =
            build_layout(ui, &tokens, font, Color32::WHITE, None, f32::INFINITY, false, None, false, style, None);
          let code = layout.job.sections.iter().find(|s| layout.job.text[s.byte_range.as_usize()].contains("main"));
          let height = MarkdownLabel::new(Id::NULL.with("md"), markdown).style(style).calculate_size(ui).y;
          result = (code.unwrap().format.font_id.size, height);
        });
        output.textures_delta.clear();
        result
      };

      let default = MarkdownStyle::default();
      let (size, height) = run(&default);
      assert_eq!(size, egui::TextStyle::Monospace.resolve(&ctx.global_style()).size);

      ctx.all_styles_mut(|style| {
        style.text_styles.insert(egui::TextStyle::Monospace, FontId::monospace(16.0));
      });
      let (size, taller) = run(&default);
      assert_eq!(size, 16.0);
      assert!(taller > height, "{markdown:?}: the cached layout keeps the old size: {taller} <= {height}");

      let (size, _) = run(&MarkdownStyle { code_font_size: Some(11.0), ..Default::default() });
      assert_eq!(size, 11.0);
    }
  }

  /// A block's cached size stays valid while text elsewhere in the document changes, as it does on
  /// every delta of a streamed reply, so the block stays culled. A change to the block itself drops it.
  #[test]
  fn a_block_size_outlives_changes_elsewhere_in_the_document() {
    let mut checked = false;
    egui::__run_test_ui(|ui| {
      let id = Id::NULL.with("block");
      let revision = |generation, kept_from| Revision { generation, kept_from, frame_key: 7 };
      let block = BlockSize {
        generation: 1,
        frame_key: 7,
        block_hash: 10,
        width: 300.0,
        block_width: 120.0,
        height: 42.0,
        loading: None,
      };
      ui.data_mut(|d| d.insert_temp(id, block));
      let no_hash = || panic!("the revision vouches for the block");

      assert_eq!(
        cached_block_size(ui, id, revision(1, None), 5, 300.0, no_hash).map(|block| block.size()),
        Some(Vec2::new(120.0, 42.0)),
        "nothing was parsed"
      );
      // Parse 2 kept the first 20 tokens of parse 1, and the block is token 5.
      assert_eq!(
        cached_block_size(ui, id, revision(2, Some((1, 20))), 5, 300.0, no_hash).map(|block| block.size()),
        Some(Vec2::new(120.0, 42.0))
      );
      // Parse 3 kept only 3 tokens, so the label hashes the block, which did not change.
      assert_eq!(
        cached_block_size(ui, id, revision(3, Some((2, 3))), 5, 300.0, || 10).map(|block| block.size()),
        Some(Vec2::new(120.0, 42.0))
      );
      assert_eq!(
        cached_block_size(ui, id, revision(4, None), 5, 300.0, || 11).map(|block| block.size()),
        None,
        "the block changed"
      );
      let other_style = Revision { frame_key: 8, ..revision(3, None) };
      assert_eq!(
        cached_block_size(ui, id, other_style, 5, 300.0, || 10).map(|block| block.size()),
        None,
        "the style changed"
      );
      assert_eq!(
        cached_block_size(ui, id, revision(3, None), 5, 600.0, || 10).map(|block| block.size()),
        None,
        "the width changed"
      );
      checked = true;
    });
    assert!(checked);
  }
}

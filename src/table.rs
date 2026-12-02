//! Markdown tables, rendered with `egui_extras::TableBuilder`.

use std::cell::RefCell;

use egui::text::LayoutJob;
use egui::{
  Align, Color32, CornerRadius, FontFamily, FontId, Id, Layout, Margin, Rect, ScrollArea, Stroke, StrokeKind,
  TextFormat, Ui, UiBuilder, Vec2,
};
use egui_extras::{Column, TableBuilder};

use crate::layout::{append_link_to_job, render_link_in_ui};
use crate::link::{ImageLoad, LinkHandler};
use crate::style::InlineCodeStyle;
use crate::types::{Alignment, ImageLink, TableData, Token, TokenStyle};

/// Render a markdown table using `egui_extras::TableBuilder`, styled by [`egui::Visuals::table`]. Return the
/// rect that the table allocated, whether a link in a cell received a click, and the images in the cells that load
/// and change the size of the table when they do, with the max width of each. When `interactable` is
/// `false`, a link has no hover and no click, and an image in a link is a plain image.
#[allow(clippy::too_many_arguments)]
pub(crate) fn show_table(
  ui: &mut Ui,
  id: Id,
  data: &TableData<'_>,
  font_id: &FontId,
  color: Color32,
  inline_code_style: &InlineCodeStyle,
  link_handler: Option<&dyn LinkHandler>,
  interactable: bool,
) -> (Rect, bool, Vec<(String, f32)>) {
  let num_cols = data.alignments.len();
  if num_cols == 0 {
    return (Rect::NOTHING, false, Vec::new());
  }

  let table_style = ui.visuals().table;
  let outline = table_style.outer_stroke;
  let margin_x = table_style.cell_margin.sum().x;
  let hyperlink_color = ui.visuals().hyperlink_color;
  let strong_color = ui.visuals().strong_text_color();
  let bold_family = FontFamily::Name("bold".into());
  let has_bold = ui.ctx().fonts(|f| f.families().contains(&bold_family));

  let cell_style = CellStyle {
    font_id,
    color,
    hyperlink_color,
    strong_color,
    has_bold,
    inline_code_style,
    link_handler,
    interactable,
    max_image_width: (ui.available_width() - margin_x - 2.0 * outline.width).max(0.0),
    loading_images: RefCell::default(),
  };
  let Measured { col_widths, header_h, row_heights } = measure_table(ui, data, &cell_style);

  // `egui_extras` takes inner sizes, without the cell margins and the lines.
  let table_width = col_widths.iter().map(|w| w + margin_x).sum::<f32>()
    + (num_cols - 1) as f32 * table_style.column_stroke.width
    + 2.0 * outline.width;
  let outer_radius = table_style.corner_radius + CornerRadius::same(outline.width.round() as u8);

  // The scroll bar of a table wider than the space floats over the bottom row, inside the outline of the table.
  // egui puts a horizontal bar at the bottom of the scroll area and gives `scroll_bar_rect` only its x range, so
  // that area has no bottom margin, and the bar stops before the rounded corners. A table that fits has no bar,
  // and keeps the bottom margin of 4 pt.
  let scrolls = table_width > ui.available_width();
  let visible = Rect::from_min_size(ui.cursor().min, Vec2::new(ui.available_width().min(table_width), 0.0));
  let corner_inset = f32::from(outer_radius.sw.max(outer_radius.se));
  let mut link_clicked = false;
  let output = ScrollArea::horizontal()
    .id_salt(id.with("scroll"))
    .content_margin(Margin { top: 0, right: 0, bottom: if scrolls { 0 } else { 4 }, left: 0 })
    .scroll_bar_rect(visible.shrink2(Vec2::new(corner_inset, 0.0)))
    .show(ui, |ui| {
      // `paint_table_chrome` paints the outline of the visible part of the table, also on an edge that the
      // scroll area cuts.
      ui.visuals_mut().table.outer_stroke = Stroke::NONE;
      let inside_outline = ui.available_rect_before_wrap().shrink(outline.width);
      // The table starts at the left edge of the label. A centered or right-aligned layout around the label
      // would make the scope reach the center or the right edge, and the outline and the header fill follow
      // the scope.
      let left_aligned = UiBuilder::new().max_rect(inside_outline).layout(Layout::top_down(Align::Min));
      let cells = ui
        .scope_builder(left_aligned, |ui| {
          // `egui_extras` puts the header line below the header, and rounds only the top corners of its fill. A
          // table with no body rows, as a streamed table is before its first row, ends at its header: it gets no
          // line, and its header fill goes behind the cells with all corners rounded.
          let header_only_fill = data.rows.is_empty().then(|| {
            let table_style = &mut ui.visuals_mut().table;
            table_style.header_stroke = Stroke::NONE;
            let fill = std::mem::replace(&mut table_style.header_fill, Color32::TRANSPARENT);
            (ui.painter().add(egui::Shape::Noop), fill)
          });
          let mut builder = TableBuilder::new(ui)
            .id_salt(id)
            .vscroll(false)
            .min_scrolled_height(0.0)
            .cell_layout(Layout::left_to_right(Align::Center));
          for &w in &col_widths {
            builder = builder.column(Column::exact(w));
          }
          builder
            .header(header_h, |mut header| {
              for (col_idx, cell_tokens) in data.headers.iter().enumerate() {
                let align = data.alignments.get(col_idx).copied().unwrap_or(Alignment::None);
                header.col(|ui| {
                  link_clicked |= render_cell(ui, cell_tokens, &cell_style, true, align);
                });
              }
            })
            .body(|body| {
              body.heterogeneous_rows(row_heights.iter().copied(), |mut row| {
                let row_data = &data.rows[row.index()];
                for (col_idx, cell_tokens) in row_data.iter().enumerate() {
                  let align = data.alignments.get(col_idx).copied().unwrap_or(Alignment::None);
                  row.col(|ui| {
                    link_clicked |= render_cell(ui, cell_tokens, &cell_style, false, align);
                  });
                }
              });
            });
          if let Some((shape, fill)) = header_only_fill {
            ui.painter().set(shape, egui::epaint::RectShape::filled(ui.min_rect(), table_style.corner_radius, fill));
          }
        })
        .response
        .rect;
      let table_rect = cells.expand(outline.width);
      ui.advance_cursor_after_rect(table_rect);
      table_rect
    });

  paint_table_chrome(ui, output.inner, output.inner_rect, outline, outer_radius);
  // The scroll area shrinks `inner_rect` to the content before it allocates.
  let size = Vec2::new(output.inner_rect.width().min(output.content_size.x), output.content_size.y);
  (Rect::from_min_size(output.inner_rect.min, size), link_clicked, cell_style.loading_images.take())
}

/// Paint the outline of the visible part of the table, and a light inner shadow on each edge that the
/// view cuts. `viewport` is `ScrollAreaOutput::inner_rect`, the available rect before the scroll area
/// shrinks it, so the height comes from the table and the width from the view. The visible rect always has
/// rounded corners, also at a cut edge.
fn paint_table_chrome(ui: &Ui, table_rect: Rect, viewport: Rect, outline: Stroke, corner_radius: CornerRadius) {
  let mut vis = table_rect.intersect(ui.clip_rect());
  vis.min.x = vis.min.x.max(viewport.min.x);
  vis.max.x = vis.max.x.min(viewport.max.x);
  if !vis.is_positive() {
    return;
  }

  let slop = outline.width.max(1.0);
  let cut_left = vis.left() > table_rect.left() + slop;
  let cut_right = vis.right() < table_rect.right() - slop;
  let cut_top = vis.top() > table_rect.top() + slop;
  let cut_bottom = vis.bottom() < table_rect.bottom() - slop;

  let painter = ui.painter_at(vis.expand(1.0));
  painter.rect_stroke(vis, corner_radius, outline, StrokeKind::Inside);

  if !(cut_left || cut_right || cut_top || cut_bottom) {
    return;
  }

  let dark = ui.visuals().dark_mode;
  if cut_right {
    paint_edge_shadow(&painter, vis, OverflowSide::Right, dark);
  }
  if cut_left {
    paint_edge_shadow(&painter, vis, OverflowSide::Left, dark);
  }
  if cut_top {
    paint_edge_shadow(&painter, vis, OverflowSide::Top, dark);
  }
  if cut_bottom {
    paint_edge_shadow(&painter, vis, OverflowSide::Bottom, dark);
  }
}

enum OverflowSide {
  Left,
  Right,
  Top,
  Bottom,
}

fn paint_edge_shadow(painter: &egui::Painter, vis: Rect, side: OverflowSide, dark: bool) {
  const SIZE: f32 = 6.0;
  let color = Color32::BLACK.gamma_multiply(if dark { 0.18 } else { 0.08 });
  let strip = match side {
    OverflowSide::Right => Rect::from_x_y_ranges((vis.right() - SIZE)..=vis.right(), vis.y_range()),
    OverflowSide::Left => Rect::from_x_y_ranges(vis.left()..=vis.left() + SIZE, vis.y_range()),
    OverflowSide::Top => Rect::from_x_y_ranges(vis.x_range(), vis.top()..=vis.top() + SIZE),
    OverflowSide::Bottom => Rect::from_x_y_ranges(vis.x_range(), (vis.bottom() - SIZE)..=vis.bottom()),
  };
  painter.add(egui::epaint::RectShape::filled(strip, 0.0, color).with_blur_width(SIZE));
}

/// The style of the text in the cells of a table, and the widest image that a cell can show.
struct CellStyle<'a> {
  font_id: &'a FontId,
  color: Color32,
  hyperlink_color: Color32,
  strong_color: Color32,
  has_bold: bool,
  inline_code_style: &'a InlineCodeStyle,
  link_handler: Option<&'a dyn LinkHandler>,
  /// Whether the label is interactable. A link has its hover and its click, and an image in a link is a link,
  /// only when it is.
  interactable: bool,
  max_image_width: f32,
  /// The images in the cells that load, with a size that changes when they do, and the max width of each.
  /// [`layout_cell`] adds them.
  loading_images: RefCell<Vec<(String, f32)>>,
}

impl CellStyle<'_> {
  fn job(&self, ui: &Ui, tokens: &[Token<'_>], is_header: bool) -> LayoutJob {
    tokens_to_layout_job(
      ui,
      tokens,
      self.font_id,
      self.color,
      self.hyperlink_color,
      self.strong_color,
      self.has_bold,
      is_header,
      self.inline_code_style,
      self.link_handler,
    )
  }
}

/// A part of a row of a cell: text and links that lay out as one job, or an image.
enum CellPart<'a, 's> {
  Text(&'a [Token<'s>]),
  Image { url: &'a str, alt: &'a str, title: Option<&'a str>, link: Option<&'a ImageLink<'s>> },
}

/// A row of a cell, between two line breaks. Each part has its size.
struct CellLine<'a, 's> {
  parts: Vec<(CellPart<'a, 's>, Vec2)>,
  size: Vec2,
}

/// The rows of a cell. A [`Token::Newline`], such as from a `<br>` tag, starts a row. An image that the label
/// does not load, without the `images` feature or after [`LinkHandler::load_image`], is part of the text: a link
/// for [`ImageLoad::Link`], or plain text for [`ImageLoad::Text`].
fn layout_cell<'a, 's>(ui: &Ui, tokens: &'a [Token<'s>], style: &CellStyle, is_header: bool) -> Vec<CellLine<'a, 's>> {
  let lines: Vec<&[Token<'s>]> = tokens.split(Token::is_newline).collect();
  let single_line = lines.len() == 1;
  let text_part = |run: &'a [Token<'s>]| {
    // `style.job` calls the link handler, which can read the context. `fonts_mut` holds a lock of the context, so
    // the job is complete before the call.
    let job = style.job(ui, run, is_header);
    let size = ui.ctx().fonts_mut(|f| f.layout_job(job)).size();
    (CellPart::Text(run), size)
  };
  lines
    .into_iter()
    .map(|line| {
      let mut parts = Vec::new();
      let mut text_start = 0;
      for (i, token) in line.iter().enumerate() {
        let Token::Image { alt, url, title, width, height, link } = token else { continue };
        if crate::image::image_load(style.link_handler, url) != ImageLoad::Load {
          continue;
        }
        if text_start < i {
          parts.push(text_part(&line[text_start..i]));
        }
        let (size, loading) = crate::image::image_size(ui, url, *width, *height, style.max_image_width);
        if loading {
          // A table measures its cells more than once, so it keeps one entry for each image.
          let mut loading_images = style.loading_images.borrow_mut();
          if !loading_images.iter().any(|(known, _)| known.as_str() == url.as_ref()) {
            loading_images.push((url.to_string(), style.max_image_width));
          }
        }
        parts.push((CellPart::Image { url, alt, title: title.as_deref(), link: link.as_deref() }, size));
        text_start = i + 1;
      }
      // An empty cell keeps the height of an empty text job.
      if text_start < line.len() || (single_line && line.is_empty()) {
        parts.push(text_part(&line[text_start..]));
      }
      let size = if parts.is_empty() {
        Vec2::new(0.0, ui.ctx().fonts_mut(|f| f.row_height(style.font_id)))
      } else {
        Vec2::new(parts.iter().map(|(_, size)| size.x).sum(), parts.iter().map(|(_, size)| size.y).fold(0.0, f32::max))
      };
      CellLine { parts, size }
    })
    .collect()
}

/// The size of a cell: its widest row, and the sum of the heights of its rows.
fn cell_size(lines: &[CellLine]) -> Vec2 {
  Vec2::new(lines.iter().map(|line| line.size.x).fold(0.0, f32::max), lines.iter().map(|line| line.size.y).sum())
}

/// Paint the rows of a cell, centered in the height of the cell, at the x that `align` gives. Return whether a
/// link in the cell received a click.
fn render_cell(ui: &mut Ui, tokens: &[Token<'_>], style: &CellStyle, is_header: bool, align: Alignment) -> bool {
  let lines = layout_cell(ui, tokens, style, is_header);
  let mut link_clicked = false;
  let rect = ui.max_rect();
  let mut y = rect.center().y - cell_size(&lines).y / 2.0;
  for line in &lines {
    let x = match align {
      Alignment::None | Alignment::Left => rect.left(),
      Alignment::Center => rect.center().x - line.size.x / 2.0,
      Alignment::Right => rect.right() - line.size.x,
    };
    let line_rect = Rect::from_min_size(egui::pos2(x, y), line.size);
    ui.scope_builder(UiBuilder::new().max_rect(line_rect).layout(Layout::left_to_right(Align::Center)), |ui| {
      ui.spacing_mut().item_spacing.x = 0.0;
      for (part, size) in &line.parts {
        match part {
          CellPart::Text(run) => link_clicked |= render_text_run(ui, run, style, is_header),
          CellPart::Image { url, alt, title, link } => {
            let image = crate::image::sized_image(ui, url, alt, *size);
            link_clicked |=
              crate::image::add_image(ui, image, alt, *title, *link, style.link_handler, style.interactable).1;
          }
        }
      }
    });
    y += line.size.y;
  }
  // In a sizing pass, `egui_extras` allocates only the rect that the cell contents used. The cell uses its whole
  // rect, so a sizing pass measures the size that a normal pass shows.
  ui.expand_to_include_rect(rect);
  link_clicked
}

/// Paint a run of text and links in a row of a cell. Return whether a link in the run received a click.
fn render_text_run(ui: &mut Ui, tokens: &[Token<'_>], style: &CellStyle, is_header: bool) -> bool {
  let has_links = tokens.iter().any(|t| match t {
    Token::Link { .. } => true,
    Token::Image { url, link, .. } => !crate::image::shows_as_text(style.link_handler, url, link.as_deref()),
    _ => false,
  });
  if !has_links {
    ui.label(style.job(ui, tokens, is_header));
    return false;
  }

  // Render tokens individually so links are clickable and dispatch through the LinkHandler. The tokens
  // hold their own spaces, so the labels sit side by side, as in the job that measured the cell.
  let (link_font, link_color) =
    link_font_and_color(style.font_id, style.hyperlink_color, style.strong_color, style.has_bold, is_header);
  let base_format = TextFormat::default();
  let mut link_clicked = false;
  for token in tokens {
    match token {
      Token::Link { text, href, title, .. } => {
        link_clicked |= render_link_in_ui(
          ui,
          text,
          href,
          title.as_deref(),
          &link_font,
          &base_format,
          link_color,
          style.link_handler,
          style.interactable,
        );
      }
      Token::Image { alt, url, link: None, .. } if crate::image::shows_as_text(style.link_handler, url, None) => {
        // Plain text in the format of the text around it, which does not reach the link handler.
        let format = token_style_to_format(
          &TokenStyle::default(),
          style.font_id,
          style.color,
          style.strong_color,
          style.has_bold,
          is_header,
          ui,
          style.inline_code_style,
        );
        let mut job = LayoutJob::default();
        job.append(crate::image::image_link_text(alt, url, None), 0.0, format);
        ui.label(job);
      }
      Token::Image { alt, url, title, link, .. } => {
        let (href, title, handler) =
          crate::image::image_link_target(url, title.as_deref(), link.as_deref(), style.link_handler);
        link_clicked |= render_link_in_ui(
          ui,
          crate::image::image_link_text(alt, url, link.as_deref()),
          href,
          title,
          &link_font,
          &base_format,
          link_color,
          handler,
          style.interactable,
        );
      }
      Token::Text { text, style: text_style } => {
        let format = token_style_to_format(
          text_style,
          style.font_id,
          style.color,
          style.strong_color,
          style.has_bold,
          is_header,
          ui,
          style.inline_code_style,
        );
        let mut job = LayoutJob::default();
        job.append(text, 0.0, format);
        ui.label(job);
      }
      _ => {}
    }
  }
  link_clicked
}

/// The font and the color of a link in a table cell. A link in the header is bold: it uses the `"bold"` font
/// family when the app registers one, else the strong text color.
#[inline]
fn link_font_and_color(
  font_id: &FontId,
  hyperlink_color: Color32,
  strong_color: Color32,
  has_bold: bool,
  is_header: bool,
) -> (FontId, Color32) {
  let mut font = font_id.clone();
  let mut color = hyperlink_color;
  if is_header {
    if has_bold {
      font.family = FontFamily::Name("bold".into());
    } else {
      color = strong_color;
    }
  }
  (font, color)
}

struct Measured {
  col_widths: Vec<f32>,
  header_h: f32,
  row_heights: Vec<f32>,
}

/// The inner width of each column, at least 40 points with the cell margins, the inner height of the header,
/// and the inner height of each row.
fn measure_table(ui: &Ui, data: &TableData<'_>, style: &CellStyle) -> Measured {
  let num_cols = data.alignments.len();
  let min_width = (40.0 - ui.visuals().table.cell_margin.sum().x).max(0.0);
  let mut widths = vec![min_width; num_cols];

  let measure = |tokens: &[Token<'_>], is_header: bool| cell_size(&layout_cell(ui, tokens, style, is_header));

  let mut header_h = 0.0_f32;
  for (col, cell) in data.headers.iter().enumerate() {
    let size = measure(cell, true);
    widths[col] = widths[col].max(size.x);
    header_h = header_h.max(size.y);
  }

  let mut row_heights = Vec::with_capacity(data.rows.len());
  for row in &data.rows {
    let mut h = 0.0_f32;
    for (col, cell) in row.iter().enumerate() {
      if col < num_cols {
        let size = measure(cell, false);
        widths[col] = widths[col].max(size.x);
        h = h.max(size.y);
      }
    }
    row_heights.push(h);
  }

  Measured { col_widths: widths, header_h, row_heights }
}

#[allow(clippy::too_many_arguments)]
fn tokens_to_layout_job(
  ui: &Ui,
  tokens: &[Token<'_>],
  font_id: &FontId,
  color: Color32,
  hyperlink_color: Color32,
  strong_color: Color32,
  has_bold: bool,
  is_header: bool,
  inline_code_style: &InlineCodeStyle,
  link_handler: Option<&dyn LinkHandler>,
) -> LayoutJob {
  let mut job = LayoutJob::default();
  for token in tokens {
    match token {
      Token::Text { text, style } => {
        let format =
          token_style_to_format(style, font_id, color, strong_color, has_bold, is_header, ui, inline_code_style);
        job.append(text, 0.0, format);
      }
      Token::Link { text, href, .. } => {
        let (link_font, link_color) = link_font_and_color(font_id, hyperlink_color, strong_color, has_bold, is_header);
        let base_format = TextFormat::default();
        append_link_to_job(
          ui,
          &mut job,
          text.as_ref(),
          href.as_ref(),
          &link_font,
          &base_format,
          link_color,
          link_handler,
        );
      }
      Token::Image { alt, url, link: None, .. } if crate::image::shows_as_text(link_handler, url, None) => {
        let format = token_style_to_format(
          &TokenStyle::default(),
          font_id,
          color,
          strong_color,
          has_bold,
          is_header,
          ui,
          inline_code_style,
        );
        job.append(crate::image::image_link_text(alt, url, None), 0.0, format);
      }
      Token::Image { alt, url, title, link, .. } => {
        let (link_font, link_color) = link_font_and_color(font_id, hyperlink_color, strong_color, has_bold, is_header);
        let base_format = TextFormat::default();
        let (href, _, handler) = crate::image::image_link_target(url, title.as_deref(), link.as_deref(), link_handler);
        append_link_to_job(
          ui,
          &mut job,
          crate::image::image_link_text(alt, url, link.as_deref()),
          href,
          &link_font,
          &base_format,
          link_color,
          handler,
        );
      }
      _ => {}
    }
  }
  job
}

#[inline]
fn apply_bold_to_format(format: &mut TextFormat, strong_color: Color32, has_bold: bool) {
  if has_bold {
    format.font_id.family = FontFamily::Name("bold".into());
  } else {
    format.color = strong_color;
  }
}

#[allow(clippy::too_many_arguments)]
fn token_style_to_format(
  style: &TokenStyle,
  font_id: &FontId,
  color: Color32,
  strong_color: Color32,
  has_bold: bool,
  is_header: bool,
  ui: &Ui,
  inline_code_style: &InlineCodeStyle,
) -> TextFormat {
  let mut format = TextFormat { font_id: font_id.clone(), color, ..Default::default() };
  if style.bold || is_header {
    apply_bold_to_format(&mut format, strong_color, has_bold);
  }
  if style.italic {
    format.italics = true;
  }
  if style.strikethrough {
    format.strikethrough = egui::Stroke::new(1.0_f32, color);
  }
  if style.inline_code {
    crate::layout::apply_inline_code_bg(&mut format, ui.visuals(), inline_code_style);
    crate::layout::apply_inline_code_font(&mut format, ui, style.bold || is_header);
  }
  format
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::types::TokenStyle;
  use egui::epaint::text::ByteRangeExt as _;
  use pulldown_cmark::CowStr;

  /// Inline code in a cell takes the margin and stroke of [`egui::Visuals::code`], so its background
  /// stays off the next word.
  #[test]
  fn inline_code_in_a_cell_keeps_its_background_off_the_next_word() {
    let code = TokenStyle { inline_code: true, ..Default::default() };
    let tokens = [
      Token::Text { text: CowStr::Borrowed("Behind the "), style: TokenStyle::default() },
      Token::Text { text: CowStr::Borrowed("images"), style: code },
      Token::Text { text: CowStr::Borrowed(" feature"), style: TokenStyle::default() },
    ];
    let mut checked = false;
    egui::__run_test_ui(|ui| {
      let font = FontId::proportional(14.0);
      let color = ui.visuals().text_color();
      let style = InlineCodeStyle::default();
      let job = tokens_to_layout_job(ui, &tokens, &font, color, color, color, false, false, &style, None);
      assert_eq!(job.text, "Behind the images feature");
      let code_section = job.sections.iter().find(|s| &job.text[s.byte_range.as_usize()] == "images");
      assert_eq!(code_section.map(|s| s.format.background_margin), Some(ui.visuals().code.margin));
      assert_eq!(code_section.map(|s| s.format.background_stroke), Some(ui.visuals().code.stroke));
      assert_eq!(code_section.map(|s| s.format.font_id.family.clone()), Some(FontFamily::Monospace));
      checked = true;
    });
    assert!(checked);
  }
}

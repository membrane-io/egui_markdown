//! A snapshot test that a table follows each field of `egui::Visuals::table`.
//!
//! Update the snapshots with `UPDATE_SNAPSHOTS=1 cargo test --test table_style`.

use egui::style::TableStyle;
use egui::{Color32, CornerRadius, Id, Margin, Stroke, Theme};
use egui_kittest::{Harness, SnapshotResults};
use egui_markdown::MarkdownLabel;

const TABLE: &str = "\
| Element | Count | Notes |
|:--------|------:|:-----:|
| Heading | 6 | Six levels |
| List | 3 | Nested |
| Table | 1 | Wide |
";

/// A table with no body rows, as a streamed table is before its first row.
const HEADER_ONLY: &str = "| Alpha | Beta |\n|---|---|\n";

/// A style with a distinct color and size for each field. A markdown table has no hovered row, no selected
/// row and no resizable column, so the red of those fields must not show.
fn table_style() -> TableStyle {
  TableStyle {
    striped: true,
    stripe_fill: Some(Color32::from_rgb(210, 240, 210)),
    header_fill: Color32::from_rgb(200, 220, 250),
    hovered_row_fill: Some(Color32::RED),
    selected_row_fill: Some(Color32::RED),
    outer_stroke: Stroke::new(2.0, Color32::from_rgb(30, 60, 160)),
    corner_radius: CornerRadius::same(8),
    header_stroke: Stroke::new(2.0, Color32::from_rgb(230, 120, 0)),
    row_stroke: Stroke::new(1.0, Color32::from_rgb(150, 150, 150)),
    column_stroke: Stroke::new(1.0, Color32::from_rgb(160, 60, 200)),
    resize_stroke: Some(Stroke::new(3.0, Color32::RED)),
    cell_margin: Margin::symmetric(8, 4),
  }
}

/// The table fits, and is cut by a view that is narrower than the table, which shows the outline and a
/// shadow on the cut edge.
#[test]
fn a_table_follows_the_table_style() {
  let mut results = SnapshotResults::new();
  for (name, size) in [("fits", [400.0, 300.0]), ("cut", [180.0, 300.0])] {
    let mut harness = Harness::builder().with_size(size).with_theme(Theme::Light).build_ui(|ui| {
      ui.visuals_mut().table = table_style();
      MarkdownLabel::new(Id::NULL.with(name), TABLE).show(ui);
    });
    harness.fit_contents();
    results.add(harness.try_snapshot(format!("table_style/{name}")));
  }
}

/// A table with no body rows ends at its header.
#[test]
fn a_header_only_table_follows_the_table_style() {
  let mut harness = Harness::builder().with_size([400.0, 300.0]).with_theme(Theme::Light).build_ui(|ui| {
    ui.visuals_mut().table = table_style();
    MarkdownLabel::new(Id::NULL.with("header_only"), HEADER_ONLY).show(ui);
  });
  harness.fit_contents();
  harness.snapshot("table_style/header_only");
}

/// A rounded style with green fills, an orange header line and a blue outline, so that a pixel check can tell
/// them from each other and from the grey background.
fn pixel_style() -> TableStyle {
  TableStyle {
    striped: true,
    stripe_fill: Some(Color32::from_rgb(0, 200, 0)),
    header_fill: Color32::from_rgb(0, 200, 0),
    outer_stroke: Stroke::new(2.0, Color32::from_rgb(0, 0, 255)),
    corner_radius: CornerRadius::same(8),
    header_stroke: Stroke::new(2.0, Color32::from_rgb(230, 120, 0)),
    row_stroke: Stroke::new(1.0, Color32::from_rgb(150, 150, 150)),
    column_stroke: Stroke::new(1.0, Color32::from_rgb(160, 60, 200)),
    cell_margin: Margin::symmetric(8, 4),
    ..TableStyle::default()
  }
}

/// The pixels of a fill or of the header line that are left of the outline or right of it, in the rows of the
/// image.
fn paint_outside_outline(image: &image::RgbaImage) -> Vec<(u32, u32)> {
  let is_fill = |p: &image::Rgba<u8>| p[1] as i32 > p[0] as i32 + 60 && p[1] as i32 > p[2] as i32 + 60;
  let is_header_line = |p: &image::Rgba<u8>| p[0] as i32 > p[1] as i32 + 60 && p[0] as i32 > p[2] as i32 + 100;
  let is_outline = |p: &image::Rgba<u8>| p[2] as i32 > p[0] as i32 + 60 && p[2] as i32 > p[1] as i32 + 60;
  let mut outside = Vec::new();
  for y in 0..image.height() {
    let outline: Vec<u32> = (0..image.width()).filter(|&x| is_outline(image.get_pixel(x, y))).collect();
    let (left, right) = (outline.first().copied(), outline.last().copied());
    for x in 0..image.width() {
      let inside = left.is_some_and(|l| x > l) && right.is_some_and(|r| x < r);
      let p = image.get_pixel(x, y);
      if (is_fill(p) || is_header_line(p)) && !inside {
        outside.push((x, y));
      }
    }
  }
  outside
}

/// Render the markdown with `pixel_style` in a view of `size`, fitted to the content.
fn render(md: &'static str, size: [f32; 2]) -> image::RgbaImage {
  let mut harness = Harness::builder().with_size(size).with_theme(Theme::Light).build_ui(move |ui| {
    ui.visuals_mut().table = pixel_style();
    MarkdownLabel::new(Id::NULL.with("pixels"), md).show(ui);
  });
  harness.fit_contents();
  harness.render().expect("render")
}

/// The height that `show` allocates for the markdown, and the height that `calculate_size` measures, with
/// `style` in the visuals.
fn heights(md: &str, style: &TableStyle) -> (f32, f32) {
  let ctx = egui::Context::default();
  let (mut shown, mut measured) = (0.0, 0.0);
  for _ in 0..2 {
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
      ui.visuals_mut().table = *style;
      measured = MarkdownLabel::new(Id::NULL.with("heights"), md).calculate_size(ui).y;
      let top = ui.min_rect().bottom();
      MarkdownLabel::new(Id::NULL.with("heights"), md).show(ui);
      shown = ui.min_rect().bottom() - top;
    });
    output.textures_delta.clear();
  }
  (shown, measured)
}

/// A table with no body rows, as a streamed table is before its first row, has no line below its header.
#[test]
fn a_header_only_table_has_no_header_line() {
  let no_line = TableStyle { header_stroke: Stroke::NONE, ..pixel_style() };
  let streamed = egui_markdown::heal("| Alpha | Beta |\n");
  for md in [HEADER_ONLY, &streamed] {
    let (shown, measured) = heights(md, &pixel_style());
    assert_eq!(shown, heights(md, &no_line).0, "{md:?}");
    assert!((measured - shown).abs() < 0.5, "{md:?}: calculate_size measured {measured}, show allocated {shown}");
  }
}

/// The fill of a header with no body rows below it is rounded at the bottom, as the outline is, and no
/// header line crosses the outline.
#[test]
fn a_header_only_table_keeps_its_fill_inside_the_outline() {
  let outside = paint_outside_outline(&render(HEADER_ONLY, [400.0, 300.0]));
  assert!(outside.is_empty(), "paint outside the outline: {outside:?}");
}

/// A table that fits keeps all of its fills inside the rounded outline.
#[test]
fn a_table_that_fits_keeps_its_fills_inside_the_outline() {
  let outside = paint_outside_outline(&render(TABLE, [400.0, 300.0]));
  assert!(outside.is_empty(), "paint outside the outline: {outside:?}");
}

/// The rects of the outline and of the fills that a label paints for the markdown with `pixel_style`, in a view
/// 400 points wide, in a left-aligned or a centered layout.
fn painted_rects(md: &str, centered: bool) -> (Vec<egui::Rect>, Vec<egui::Rect>) {
  fn collect(shape: &egui::Shape, outline: &mut Vec<egui::Rect>, fills: &mut Vec<egui::Rect>) {
    match shape {
      egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, outline, fills)),
      egui::Shape::Rect(rect) if rect.stroke.color == pixel_style().outer_stroke.color => outline.push(rect.rect),
      egui::Shape::Rect(rect) if rect.fill == pixel_style().header_fill => fills.push(rect.rect),
      _ => {}
    }
  }
  let ctx = egui::Context::default();
  let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0));
  let (mut outline, mut fills) = (Vec::new(), Vec::new());
  for _ in 0..2 {
    let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
      ui.visuals_mut().table = pixel_style();
      let show = |ui: &mut egui::Ui| {
        MarkdownLabel::new(Id::NULL.with("rects"), md).show(ui);
      };
      if centered {
        ui.vertical_centered(show).inner
      } else {
        show(ui)
      }
    });
    output.textures_delta.clear();
    (outline, fills) = (Vec::new(), Vec::new());
    for clipped in &output.shapes {
      collect(&clipped.shape, &mut outline, &mut fills);
    }
  }
  (outline, fills)
}

/// In a centered layout, a table starts at the left edge of the label, and its outline and the fill of a header
/// with no body rows end at the last column, as they do in a left-aligned layout, and not at the center of the
/// layout.
#[test]
fn a_centered_table_is_as_wide_as_its_columns() {
  for md in [HEADER_ONLY, TABLE] {
    let (left_outline, left_fills) = painted_rects(md, false);
    let (centered_outline, centered_fills) = painted_rects(md, true);
    assert_eq!(left_outline.len(), 1, "{md:?}: {left_outline:?}");
    assert_eq!(centered_outline, left_outline, "{md:?}: outline");
    assert_eq!(centered_fills, left_fills, "{md:?}: fills");
  }
}

/// `calculate_size` measures the height that `show` allocates for a table in a centered layout.
#[test]
fn calculate_size_matches_show_for_a_centered_table() {
  for md in [HEADER_ONLY, TABLE] {
    let ctx = egui::Context::default();
    let (mut shown, mut measured) = (0.0, 0.0);
    for _ in 0..2 {
      let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        ui.visuals_mut().table = pixel_style();
        ui.vertical_centered(|ui| {
          measured = MarkdownLabel::new(Id::NULL.with("centered"), md).calculate_size(ui).y;
          let top = ui.min_rect().bottom();
          MarkdownLabel::new(Id::NULL.with("centered"), md).show(ui);
          shown = ui.min_rect().bottom() - top;
        });
      });
      output.textures_delta.clear();
    }
    assert!((measured - shown).abs() < 0.5, "{md:?}: calculate_size measured {measured}, show allocated {shown}");
  }
}

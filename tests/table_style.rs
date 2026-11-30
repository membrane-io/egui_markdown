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

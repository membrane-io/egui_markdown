//! The options of the label, and the controls that change them.

use eframe::egui;
use egui::{FontId, Ui};
use egui_markdown::{MarkdownLabel, MarkdownStyle, OverflowWrap};

/// The wrap mode of the label.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum WrapMode {
  /// No call, so the label uses the wrap mode of the `Ui`.
  Ui,
  Wrap,
  Truncate,
  Extend,
}

/// Each option of the label that the controls change.
pub struct Settings {
  pub limit_width: bool,
  /// The largest width of the label, with `limit_width`.
  pub width: f32,
  pub custom_font: bool,
  /// The size of the body font, with `custom_font`.
  pub font_size: f32,
  pub hug_content: bool,
  pub overflow_wrap: OverflowWrap,
  pub wrap: WrapMode,
  pub limit_lines: bool,
  /// The row limit, with `limit_lines`.
  pub max_lines: u32,

  pub selectable: bool,
  pub interactable: bool,
  /// Give the label the `LinkHandler` of the showcase. Without it, the label loads every image.
  pub link_handler: bool,
  pub url_in_tooltip: bool,

  pub scroll_code_blocks: bool,
  pub shrink_code_blocks: bool,
  pub limit_code_width: bool,
  /// The smallest code block width, with `limit_code_width`.
  pub code_block_min_width: f32,
  pub code_block_buttons: bool,
  pub code_block_buttons_on_hover: bool,
  /// The syntect themes, and the name of the theme of the label. `None` uses the default themes.
  #[cfg(feature = "syntax_highlighting")]
  pub code_themes: syntect::highlighting::ThemeSet,
  #[cfg(feature = "syntax_highlighting")]
  pub code_theme: Option<String>,

  pub style: MarkdownStyle,
}

impl Default for Settings {
  fn default() -> Self {
    Self {
      limit_width: false,
      width: 480.0,
      custom_font: false,
      font_size: 14.0,
      hug_content: false,
      overflow_wrap: OverflowWrap::Normal,
      wrap: WrapMode::Ui,
      limit_lines: false,
      max_lines: 3,
      selectable: true,
      interactable: true,
      link_handler: true,
      url_in_tooltip: true,
      scroll_code_blocks: false,
      shrink_code_blocks: false,
      limit_code_width: false,
      code_block_min_width: 200.0,
      code_block_buttons: true,
      code_block_buttons_on_hover: false,
      #[cfg(feature = "syntax_highlighting")]
      code_themes: syntect::highlighting::ThemeSet::load_defaults(),
      #[cfg(feature = "syntax_highlighting")]
      code_theme: None,
      style: MarkdownStyle::default(),
    }
  }
}

impl Settings {
  /// Give `label` each option. The caller adds the options of the stream and the link handler.
  pub fn apply<'a>(&'a self, mut label: MarkdownLabel<'a>) -> MarkdownLabel<'a> {
    label = label
      .hug_content(self.hug_content)
      .overflow_wrap(self.overflow_wrap)
      .selectable(self.selectable)
      .interactable(self.interactable)
      .scroll_code_blocks(self.scroll_code_blocks)
      .shrink_code_blocks(self.shrink_code_blocks)
      .code_block_min_width(self.limit_code_width.then_some(self.code_block_min_width))
      .code_block_buttons_on_hover(self.code_block_buttons_on_hover)
      .style(&self.style);
    if self.custom_font {
      label = label.font(FontId::proportional(self.font_size));
    }
    label = match self.wrap {
      WrapMode::Ui => label,
      WrapMode::Wrap => label.wrap(),
      WrapMode::Truncate => label.truncate(),
      WrapMode::Extend => label.extend(),
    };
    if self.limit_lines {
      label = label.max_lines(self.max_lines);
    }
    if self.code_block_buttons {
      label = label.code_block_buttons(&code_block_buttons);
    }
    #[cfg(feature = "syntax_highlighting")]
    if let Some(theme) = self.code_theme.as_ref().and_then(|name| self.code_themes.themes.get(name)) {
      label = label.code_theme(theme);
    }
    label
  }

  pub fn layout_ui(&mut self, ui: &mut Ui) {
    egui::widgets::global_theme_preference_buttons(ui);
    ui.horizontal(|ui| {
      ui.checkbox(&mut self.limit_width, "Limit");
      ui.add_enabled(self.limit_width, egui::Slider::new(&mut self.width, 50.0..=1200.0).suffix(" pt").text("width"));
    });
    ui.horizontal(|ui| {
      ui.checkbox(&mut self.custom_font, "Set");
      ui.add_enabled(
        self.custom_font,
        egui::Slider::new(&mut self.font_size, 6.0..=40.0).suffix(" pt").text("font size"),
      );
    });
    ui.checkbox(&mut self.hug_content, "hug_content");
    ui.horizontal(|ui| {
      ui.label("overflow_wrap:");
      ui.radio_value(&mut self.overflow_wrap, OverflowWrap::Normal, "Normal");
      ui.radio_value(&mut self.overflow_wrap, OverflowWrap::BreakAll, "BreakAll");
    });
    ui.horizontal_wrapped(|ui| {
      ui.label("Wrap mode:");
      ui.radio_value(&mut self.wrap, WrapMode::Ui, "Ui");
      ui.radio_value(&mut self.wrap, WrapMode::Wrap, "wrap");
      ui.radio_value(&mut self.wrap, WrapMode::Truncate, "truncate");
      ui.radio_value(&mut self.wrap, WrapMode::Extend, "extend");
    });
    ui.horizontal(|ui| {
      let checkbox = ui.checkbox(&mut self.limit_lines, "max_lines");
      ui.add_enabled(self.limit_lines, egui::DragValue::new(&mut self.max_lines).range(1..=100))
        .labelled_by(checkbox.id);
    });
  }

  pub fn interaction_ui(&mut self, ui: &mut Ui) {
    ui.checkbox(&mut self.selectable, "selectable");
    ui.checkbox(&mut self.interactable, "interactable");
    ui.checkbox(&mut self.link_handler, "Link handler").on_hover_text(
      "The LinkHandler of the example styles the app links of section 21 and chooses the images to load. \
       Without it, the label loads every image.",
    );
    ui.checkbox(&mut self.url_in_tooltip, "url_in_tooltip").on_hover_text("Show the href of a link with no title.");
  }

  pub fn code_ui(&mut self, ui: &mut Ui) {
    ui.checkbox(&mut self.scroll_code_blocks, "scroll_code_blocks");
    ui.checkbox(&mut self.shrink_code_blocks, "shrink_code_blocks");
    ui.horizontal(|ui| {
      ui.checkbox(&mut self.limit_code_width, "Set");
      ui.add_enabled(
        self.limit_code_width,
        egui::Slider::new(&mut self.code_block_min_width, 0.0..=800.0).text("code_block_min_width"),
      );
    });
    ui.checkbox(&mut self.code_block_buttons, "code_block_buttons");
    ui.add_enabled(
      self.code_block_buttons,
      egui::Checkbox::new(&mut self.code_block_buttons_on_hover, "code_block_buttons_on_hover"),
    );
    #[cfg(feature = "syntax_highlighting")]
    egui::ComboBox::from_label("code_theme").selected_text(self.code_theme.as_deref().unwrap_or("Default")).show_ui(
      ui,
      |ui| {
        ui.selectable_value(&mut self.code_theme, None, "Default");
        for name in self.code_themes.themes.keys() {
          ui.selectable_value(&mut self.code_theme, Some(name.clone()), name);
        }
      },
    );
    #[cfg(not(feature = "syntax_highlighting"))]
    ui.weak("Build with the `syntax_highlighting` feature to choose a code theme.");
  }

  pub fn style_ui(&mut self, ui: &mut Ui) {
    egui::CollapsingHeader::new("MarkdownStyle").show(ui, |ui| {
      if ui.button("Reset").clicked() {
        self.style = MarkdownStyle::default();
      }
      self.style.ui(ui);
    });
    // Tables take their look from the egui visuals of the current theme, for every table of the app.
    egui::CollapsingHeader::new("Visuals::table").show(ui, |ui| {
      let mut table = ui.visuals().table;
      table.ui(ui);
      ui.ctx().global_style_mut(|style| style.visuals.table = table);
    });
  }
}

/// Add the buttons of one code block. The label lays them out from right to left, over the top right
/// corner of the block.
fn code_block_buttons(ui: &mut Ui, code: &str, language: &str) {
  if ui.button("Copy").clicked() {
    ui.ctx().copy_text(code.to_owned());
  }
  if !language.is_empty() {
    ui.weak(language);
  }
}

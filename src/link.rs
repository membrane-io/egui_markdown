//! The [`LinkHandler`] trait, which changes how links look and what a click on a link does.

use egui::{text::LayoutJob, Color32, FontId, OpenUrl, Rect, Response, Ui, Vec2};
use std::ops::Range;

/// Changes how the links of a [`crate::MarkdownLabel`] look and what a click on a link does.
///
/// Give a handler to the label with [`crate::MarkdownLabel::link_handler`]. Each method has a default, so a
/// handler implements only the methods that it needs. A chat app can show a mention as a badge, and a
/// documentation viewer can open a link in the app instead of in the browser.
///
/// # Layout
///
/// The label asks the handler about each link in this order, and uses the first answer that applies:
///
/// 1. [`Self::is_block_widget`]: the link becomes a widget with rows of its own. The label ends the galley of
///    the text before the link, calls [`Self::block_widget`], and starts a new galley for the text after it.
/// 2. [`Self::inline_widget_size`]: the link becomes a widget inside the text. The label reserves space in the
///    text, and calls [`Self::paint_inline_widget`] after it places the galley.
/// 3. [`Self::layout_link`]: the handler writes the sections of the link into the layout job, for example
///    an icon and colored text.
/// 4. [`Self::link_style`]: the handler changes the color of the link and the hover underline.
/// 5. Else the link has the hyperlink color of the egui visuals.
///
/// A link takes the size, the weight and the slant of the text around it, so a link in a heading has the
/// size of the heading.
///
/// # Interaction
///
/// - **Hover**: the cursor is a pointing hand, and the link is underlined unless [`LinkStyle::underline`]
///   is `false`. The tooltip is [`Self::hover_text`], else the title of the link, else the href when
///   [`egui::Style::url_in_tooltip`] is set and the href is not empty. An inline widget gets no underline
///   and no tooltip.
/// - **Click**: a primary click or a middle click calls [`Self::click`]. When it returns `false`, the label
///   opens the href as [`egui::Hyperlink`] does: in a new tab after a middle click or a click with a modifier
///   key, else in the same tab. A click on a link with an empty href, which [`crate::heal`] gives until the
///   URL arrives, does nothing.
/// - **Table cell**: a link in a table cell has the same hover and click as a link in the text.
/// - **Image**: without the `images` feature, an image that is not in a link shows as a link to the image,
///   with the hover and click of a link, but the label does not call the `LinkHandler` for it. With the
///   feature, the label calls [`Self::load_image`] with the URL of each image, and the answer decides which
///   other methods see that URL. [`ImageLoad::Load`] shows the image, and no other method sees the URL.
///   [`ImageLoad::Link`] shows the same link as without the feature, with the handler: in the text, the
///   label calls [`Self::hover_text`] and [`Self::click`] with the URL; in a table cell, the link is a link
///   in the cell, so the label also calls [`Self::link_style`], [`Self::is_block_widget`],
///   [`Self::inline_widget_size`] and [`Self::layout_link`] with the URL, each frame and even when the label
///   is not interactable, and the widget methods when those ask for a widget. [`ImageLoad::Text`] shows the
///   alt text as plain text, in the text and in a table cell, and no other method sees the URL.
/// - **Linked image**: an image in a link, such as `[![logo](logo.png)](https://site)`, is a link to the
///   href of the link, and the label calls the `LinkHandler` with that href. The tooltip uses the title of
///   the image, else the title of the link. With the `images` feature, the image has the hover, the tooltip
///   and the click of a link, but no underline, and the handler does not change how it looks. Without the
///   `images` feature, a linked image in a table cell uses the handler as any link in a cell does: with
///   [`Self::link_style`], [`Self::layout_link`] and the widgets. In the text, the label shows a plain
///   [`egui::Ui::link`] that uses only [`Self::hover_text`] and [`Self::click`] of the handler. A linked image
///   that [`Self::load_image`] does not load, with [`ImageLoad::Link`] or [`ImageLoad::Text`], shows as it
///   does without the feature, except that an image with no alt text shows the href of the link as its text,
///   not the URL of the image.
/// - **Split link**: a break or an image in the text of a link, as in `[a<br>b](url)`, splits the link into
///   parts, and a click reaches [`Self::click`] once for each part, with the text of that part. A link that
///   the handler shows as a block widget or an inline widget is also shown once for each part, as one widget
///   for each part.
/// - **Formatted link**: formatting in the text of a link, as in `[**bold** text](url)`, does not split it for
///   the handler. The label calls [`Self::is_block_widget`], [`Self::inline_widget_size`] and
///   [`Self::layout_link`] once for the link, with its whole text, `bold text`, and a click reaches
///   [`Self::click`] with that text. The `font` of [`Self::inline_widget_size`] and [`Self::layout_link`] is the
///   font of the text around the link, in bold when bold covers all the text of the link, as in `[**bold text**](url)`,
///   and the app registers a bold font. Inline code and strikethrough in the link never reach the handler, so
///   ``[`code`](url)`` gets the font of the text around it. When the handler takes the link over, the label shows
///   the sections of the handler, without the formatting of the runs. Else each run shows in its own style.
/// - **Cache**: the label caches its layout. [`Self::id`] is part of the cache key. A handler that changes how
///   it lays out a link, or which images it loads, changes its id.
pub trait LinkHandler {
  /// The color of the link and whether it shows an underline on hover. Return `None` for the default
  /// style.
  fn link_style(&self, _href: &str) -> Option<LinkStyle> {
    None
  }

  /// The text of the tooltip that shows while the pointer is on the link, for example where the link goes
  /// when its text does not say. Return `None` for the title of the link, such as `"Docs"` in
  /// `[text](url "Docs")`. A link with no title shows the href when [`egui::Style::url_in_tooltip`] is
  /// set, and no tooltip when it is not.
  fn hover_text(&self, _href: &str) -> Option<String> {
    None
  }

  /// React to a primary click or a middle click on the link. Return `true` when the handler used the click,
  /// and `false` to let the label open the href, as [`egui::Hyperlink`] does.
  fn click(&self, _text: &str, _href: &str, _ui: &mut Ui) -> bool {
    false
  }

  /// Append the sections of the link to the [`LayoutJob`]. Return `true` when the handler appended them, and
  /// `false` for the default text.
  ///
  /// The handler can append many sections with different fonts, colors and backgrounds, such as an icon and
  /// colored text. The label maps each section that the handler appends to the link, so that hover and click
  /// work on all of them. `font` is the font of the text around the link, and `color` is the link color.
  ///
  /// A section with no [`egui::TextFormat::line_height`] gets the row height of the text around the link, or
  /// the row height of its own font when that is taller, so that a row that holds only the link is as tall as
  /// a row of text. A section with a line height keeps it. egui centers a section in its line height, whatever
  /// its [`egui::TextFormat::valign`] says, so the section is then centered in that row height and its `valign`
  /// has no effect. A handler that places its text in the row, such as a superscript, sets the line height of
  /// the section itself, and the `valign` places that height in the row.
  ///
  /// For an inline widget, the label calls this method with [`Color32::TRANSPARENT`] as `color`. The
  /// sections that the handler appends set the width of the widget, and they must use that color so that
  /// the widget hides them.
  fn layout_link(
    &self,
    _ui: &Ui,
    _text: &str,
    _href: &str,
    _job: &mut LayoutJob,
    _font: &FontId,
    _color: Color32,
  ) -> bool {
    false
  }

  /// Return `Some(size)` to show the link as a widget inside the text. Return `None`, the default, for a
  /// link.
  ///
  /// The label uses only the height: it is the row height of the space that the label reserves. The text of
  /// the space sets the width. That text is the text from [`Self::layout_link`] when it returns `true`, else
  /// the link text in a transparent monospace font.
  fn inline_widget_size(&self, _href: &str, _font: &FontId) -> Option<Vec2> {
    None
  }

  /// Paint the widget of the link over the space that [`Self::inline_widget_size`] reserved.
  ///
  /// The label calls this method after it places the galley, once for each link, with the whole text of the link,
  /// also when the text has formatting. `rows` holds one [`InlineWidgetRow`] for each row that the space covers,
  /// from top to bottom. `font` is the font that [`Self::layout_link`] received for the link. `ui` is a child that allocates no
  /// space in the label, so a widget larger than its rows paints over the text around it instead of moving it.
  fn paint_inline_widget(&self, _ui: &mut Ui, _text: &str, _href: &str, _font: &FontId, _rows: &[InlineWidgetRow]) {}

  /// Return `true` to show the link as a widget with rows of its own, which [`Self::block_widget`] renders.
  ///
  /// The widget takes rows of its own, with block spacing above and below it. A link in the middle of a
  /// paragraph splits the paragraph there, so a block widget reads best as a paragraph of its own.
  fn is_block_widget(&self, _href: &str) -> bool {
    false
  }

  /// Render the widget of a link for which [`Self::is_block_widget`] returned `true`. The handler can add
  /// any egui widget to `ui`. Return its response, or `None` when the handler added nothing.
  fn block_widget(&self, _ui: &mut Ui, _text: &str, _href: &str) -> Option<Response> {
    None
  }

  /// Whether the label loads the image at `url`, or what it shows instead. The default is
  /// [`ImageLoad::Load`].
  ///
  /// With the `images` feature, the label asks before it loads an image: an image in the text, in a table cell
  /// and in a link, and the `src` of an `<img>` tag. [`crate::MarkdownLabel::calculate_size`] asks too, since
  /// it measures the image. `url` is the URL of the image, not the href of a link around it. Without the
  /// `images` feature, the label loads no image and does not call this method.
  ///
  /// While a reply streams, `url` can be empty or partial. [`crate::heal`] gives `![alt](https://ex` an empty
  /// URL until the URL is complete. A reference-style image, such as `![alt][r]` with
  /// `[r]: https://img.example/a.png` below it, has the URL of its definition, so the label asks about each part
  /// of that URL as it streams: `h`, `ht`, and on to `https://img.example` and `https://img.example/a.p`. With
  /// [`ImageLoad::Load`], the label loads each of them. A policy that allows a host should parse the URL and
  /// compare its host, not match a prefix of the string: `https://img.example` is also a prefix of
  /// `https://img.example.net/a.png`, whose host is another site.
  ///
  /// An image that the label does not load shows its alt text. When the alt text is empty, an image that is not
  /// in a link shows its URL:
  ///
  /// - [`ImageLoad::Link`] shows it as a link to `url`, as without the `images` feature. A click calls
  ///   [`Self::click`] with `url`, and when that returns `false`, the label opens `url`, so the user can still
  ///   open the image. In untrusted text the alt text can be anything, such as "Click to verify", and the
  ///   click visits a URL that the author of the text chose.
  /// - [`ImageLoad::Text`] shows it as plain text, with no hover, no click and no link, and no other method of
  ///   the handler sees `url`. It suits untrusted text, such as the reply of an agent.
  ///
  /// The trait docs list the methods that see `url` for each answer. An image in a link, such as
  /// `[![alt](url)](https://site)`, that the label does not load is part of the link around it, for both
  /// answers: it shows as a link to the href of that link, with the handler, as any link does. That href is
  /// a link of the text, which the label shows as a link anyway, and not the URL of the image. When the alt text
  /// is empty, the link shows that href as its text, so that the handler does not see `url` as the text of the
  /// link.
  ///
  /// The label asks each frame, and a few times each frame for an image in a table cell, so the method must
  /// be cheap. The label caches the layout of the text with the answers of this method. For one [`Self::id`],
  /// the answer for a URL must not change. A handler whose answers change, for example after the user asks to
  /// load the images of a message, returns a new [`Self::id`].
  ///
  /// A loaded image can tell a third party that the user saw the text, or fetch a large file. An app that
  /// shows untrusted text, such as the reply of an agent, can show remote images as text until the user asks
  /// for them, and still load the images that it includes with [`egui::Context::include_bytes`]:
  ///
  /// ```
  /// use egui_markdown::{ImageLoad, LinkHandler};
  ///
  /// struct AgentReply {
  ///   /// Whether the user asked to load the images of the reply.
  ///   load_remote: bool,
  /// }
  ///
  /// impl LinkHandler for AgentReply {
  ///   fn load_image(&self, url: &str) -> ImageLoad {
  ///     // The app includes its images under the `bytes://` scheme, which no loader fetches from the network,
  ///     // so a check of the scheme is enough. A check of a host parses the URL.
  ///     if self.load_remote || url.starts_with("bytes://") {
  ///       ImageLoad::Load
  ///     } else {
  ///       ImageLoad::Text
  ///     }
  ///   }
  ///
  ///   // The answers of `load_image` change with `load_remote`, so the id changes with it. With
  ///   // `load_remote`, the handler loads each image, as the default handler with the id 0 does. Without it,
  ///   // the id differs from 0, so that the label does not reuse a layout with the images loaded.
  ///   fn id(&self) -> u64 {
  ///     if self.load_remote {
  ///       0
  ///     } else {
  ///       1
  ///     }
  ///   }
  /// }
  /// ```
  fn load_image(&self, _url: &str) -> ImageLoad {
    ImageLoad::Load
  }

  /// A number that the label adds to the keys of its layout caches. Return a new number when the handler
  /// lays out the same link in a different way, or gives a new answer in [`Self::load_image`], so that the
  /// label lays out the text again.
  fn id(&self) -> u64 {
    0
  }
}

/// The part of an inline widget placeholder in one row of the galley.
#[derive(Clone, Debug)]
pub struct InlineWidgetRow {
  /// The screen rect from the left edge of the first glyph to the right edge of the last glyph, at the
  /// full height of the row.
  pub rect: Rect,
  /// The characters of the row, counted from the first character that [`LinkHandler::layout_link`]
  /// appended for the link.
  pub chars: Range<usize>,
}

/// The style of one link, from [`LinkHandler::link_style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkStyle {
  /// Custom text color, or `None` for the default hyperlink color.
  pub color: Option<Color32>,
  /// Whether to draw an underline under the link text while the pointer is on the link.
  pub underline: bool,
}

/// What a label does with an image, from [`LinkHandler::load_image`].
///
/// An image that the label does not load shows its alt text, or its URL when the alt text is empty. An image
/// in a link that the label does not load is part of the link, for [`Self::Link`] and [`Self::Text`]: it shows
/// its alt text, or the href of the link when the alt text is empty.
///
/// A later version can add an answer, so a `match` outside this crate needs a wildcard arm:
///
/// ```compile_fail
/// # use egui_markdown::ImageLoad;
/// fn loads(answer: ImageLoad) -> bool {
///   match answer {
///     ImageLoad::Load => true,
///     ImageLoad::Link | ImageLoad::Text => false,
///   }
/// }
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ImageLoad {
  /// Load the image and show it.
  #[default]
  Load,
  /// Do not load the image. Show a link to the image, as without the `images` feature. A click calls
  /// [`LinkHandler::click`], and opens the URL of the image when that returns `false`.
  Link,
  /// Do not load the image. Show plain text, with no link and no click. No other method of the
  /// [`LinkHandler`] sees the URL of the image.
  Text,
}

/// Whether `response` received a click that opens a link: a primary click, or a middle click.
pub(crate) fn link_clicked(response: &Response) -> bool {
  response.clicked() || response.middle_clicked()
}

/// Open `url` after a [`link_clicked`] on `response`, the way [`egui::Hyperlink`] does: in a new tab after a
/// middle-click or a click with a modifier key.
pub(crate) fn open_clicked_url(ui: &Ui, response: &Response, url: &str) {
  let new_tab = response.clicked_with_open_in_background();
  ui.ctx().open_url(OpenUrl { url: url.to_owned(), new_tab });
}

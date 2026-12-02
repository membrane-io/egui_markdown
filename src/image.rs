use egui::load::{SizedTexture, TexturePoll};
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{Align, Color32, Ui, Vec2};

use crate::link::{ImageLoad, LinkHandler};
use crate::types::ImageLink;

/// The side of the square that an image takes while it loads, the same as in [`egui::Image`].
const LOADING_SIDE: f32 = 24.0;

/// What the label does with the image at `url`: the answer of [`LinkHandler::load_image`] with the `images`
/// feature, else [`ImageLoad::Link`]. The label creates an [`egui::Image`] only for [`ImageLoad::Load`], so that
/// no loader sees the URL of another image. Each caller asks before [`image_size`], [`failed_to_load`],
/// [`sized_image`] or [`failed_image`].
pub(crate) fn image_load(handler: Option<&dyn LinkHandler>, url: &str) -> ImageLoad {
  if !cfg!(feature = "images") {
    return ImageLoad::Link;
  }
  handler.map_or(ImageLoad::Load, |handler| handler.load_image(url))
}

/// Whether the label shows the image at `url` as plain text: [`ImageLoad::Text`] for an image that is not in a
/// link. An image in a link that the label does not load is part of the link, and shows as a link to its href.
pub(crate) fn shows_as_text(handler: Option<&dyn LinkHandler>, url: &str, link: Option<&ImageLink<'_>>) -> bool {
  link.is_none() && image_load(handler, url) == ImageLoad::Text
}

/// The size of the image at `url` in a space that is `max_width` wide.
///
/// `width` and `height` come from the attributes of an `<img>` tag. When the tag gives only one of
/// them, the other one keeps the aspect ratio of the image. When it gives neither, the image has the
/// size of its texture. Until the image loads, a side that the tag does not give is
/// [`LOADING_SIDE`], or the side that the tag gives. A wider image shrinks to `max_width` and keeps its
/// aspect ratio.
///
/// Also return whether the size changes when the image loads: the image loads, and the tag does not give both
/// sides. A label that culls such a block polls the image and lays the block out again once it loads.
pub(crate) fn image_size(ui: &Ui, url: &str, width: Option<u16>, height: Option<u16>, max_width: f32) -> (Vec2, bool) {
  let source = source_size(ui, url, max_width);
  let loading = matches!(source, Ok(None)) && (width.is_none() || height.is_none());
  let size = match (width.map(f32::from), height.map(f32::from), source.ok().flatten()) {
    (Some(width), Some(height), _) => Vec2::new(width, height),
    (Some(width), None, Some(source)) => Vec2::new(width, width * source.y / source.x),
    (None, Some(height), Some(source)) => Vec2::new(height * source.x / source.y, height),
    (None, None, Some(source)) => source,
    (Some(side), None, None) | (None, Some(side), None) => Vec2::splat(side),
    (None, None, None) => Vec2::splat(LOADING_SIDE),
  };
  let size = if size.x > max_width && max_width > 0.0 { size * (max_width / size.x) } else { size };
  (size, loading)
}

/// Whether the image at `url` still loads, as [`image_size`] asks for it with `max_width`. A label that culls a
/// block with an image that loads asks on each frame, which keeps the image loading, as a layout of the block would.
pub(crate) fn loads(ui: &Ui, url: &str, max_width: f32) -> bool {
  matches!(source_size(ui, url, max_width), Ok(None))
}

/// Whether the image at `url` failed to load. An image that loads, or that has loaded, did not fail.
pub(crate) fn failed_to_load(ui: &Ui, url: &str, max_width: f32) -> bool {
  source_size(ui, url, max_width).is_err()
}

/// The size of the texture of the image at `url`, in points, or `None` while the image loads.
///
/// The loader of an SVG rasterizes it to fit a square that is `max_width` wide, as an image with the default fit
/// of [`egui::Image`] asks, but no larger than a texture can be. The texture tells the size that the SVG gives.
fn source_size(ui: &Ui, url: &str, max_width: f32) -> Result<Option<Vec2>, egui::load::LoadError> {
  let side = max_width.min(max_texture_side(ui));
  let poll = egui::Image::new(url).load_for_size(ui.ctx(), Vec2::splat(side))?;
  Ok(poll.size().filter(|size| size.x > 0.0 && size.y > 0.0))
}

/// The largest side of a texture, in points. It depends on the backend.
fn max_texture_side(ui: &Ui) -> f32 {
  ui.ctx().input(|i| i.max_texture_side) as f32 / ui.pixels_per_point()
}

/// Add `image` to `ui`. Return its response, and whether a click on it opened a link.
///
/// An image in a link is a link to the href of the link: it has the hover, the tooltip and the click of a
/// link, and the accessibility role of a link with the alt text as its name, else the href when the alt text
/// is empty. When the label is not `interactable`, an image in a link is a plain image. The tooltip text comes from
/// [`crate::layout::link_tooltip`] with the title of the image, else the title of the link. A browser does
/// the same for `<a title><img title></a>`: it shows the title of the element under the pointer, and the
/// title of the link when the image has none.
pub(crate) fn add_image(
  ui: &mut Ui,
  image: egui::Image<'_>,
  alt: &str,
  title: Option<&str>,
  link: Option<&ImageLink<'_>>,
  handler: Option<&dyn LinkHandler>,
  interactable: bool,
) -> (egui::Response, bool) {
  let Some(link) = link.filter(|_| interactable) else { return (ui.add(image), false) };
  let mut response = ui.add(image.sense(egui::Sense::click()));
  let enabled = ui.is_enabled();
  let name = if alt.is_empty() { link.href.as_ref() } else { alt };
  response.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Link, enabled, name));
  response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
  if let Some(tooltip) = crate::layout::link_tooltip(ui, handler, &link.href, title.or(link.title.as_deref())) {
    response = response.on_hover_text_at_pointer(tooltip);
  }
  let clicked = crate::link::link_clicked(&response);
  if clicked {
    crate::layout::open_link(ui, &response, handler, alt, &link.href);
  }
  (response, clicked)
}

/// The href, the title and the link handler of the link that shows an image that the label does not load.
///
/// An image in a link links to the href of the link, and uses `handler`, because the link is a markdown link.
/// The title is the title of the image, else the title of the link. An image that is not in a link links to
/// its `url`, with its `title`. Without the `images` feature, that link has no link handler. With the feature,
/// the label shows the link only for an image for which [`LinkHandler::load_image`] returned
/// [`ImageLoad::Link`], and the link uses `handler`, so that the handler sees a click on the image.
pub(crate) fn image_link_target<'a>(
  url: &'a str,
  title: Option<&'a str>,
  link: Option<&'a ImageLink<'_>>,
  handler: Option<&'a dyn LinkHandler>,
) -> (&'a str, Option<&'a str>, Option<&'a dyn LinkHandler>) {
  match link {
    Some(link) => (&link.href, title.or(link.title.as_deref()), handler),
    None => (url, title, handler.filter(|_| cfg!(feature = "images"))),
  }
}

/// The text that stands for an image that the label does not load, as a link or as plain text: the alt text, or
/// the URL when the image has no alt text.
///
/// With the `images` feature, an image in a link with no alt text shows the href of the link instead, as a
/// screen reader names a loaded image in a link. The image is part of the link, so the text reaches the link
/// handler, and no method but [`LinkHandler::load_image`] may see the URL of the image. Without the feature, the
/// label does not ask [`LinkHandler::load_image`], and the image shows its URL, as before.
pub(crate) fn image_link_text<'a>(alt: &'a str, url: &'a str, link: Option<&'a ImageLink<'_>>) -> &'a str {
  if !alt.is_empty() {
    alt
  } else if let Some(link) = link.filter(|_| cfg!(feature = "images")) {
    &link.href
  } else {
    url
  }
}

/// The image at `url` at exactly `size`, with a spinner while it loads. `size` comes from
/// [`image_size`], so it already has the aspect ratio that the image must show at.
///
/// egui asks the loader of an SVG for the size that the image shows at, in pixels, so that the SVG is sharp. When
/// that is larger than a texture can be, the loader rasterizes the SVG smaller, with the same aspect ratio, and
/// egui stretches the texture to `size`. Until that texture is ready, the image takes its size.
pub(crate) fn sized_image<'a>(ui: &Ui, url: &'a str, alt: &str, size: Vec2) -> egui::Image<'a> {
  let image = egui::Image::new(url).fit_to_exact_size(size).maintain_aspect_ratio(false);
  let max_side = max_texture_side(ui);
  if size.max_elem() <= max_side {
    return with_alt_text(image, alt);
  }
  // `max_size` bounds the size that egui asks the loader for, but also the size that the image shows at. A
  // texture that is ready shows at `size`.
  let image = image.max_size(size * (max_side / size.max_elem()));
  match image.load_for_size(ui.ctx(), size) {
    Ok(TexturePoll::Ready { texture }) => {
      with_alt_text(egui::Image::from_texture(SizedTexture::new(texture.id, size)), alt)
    }
    _ => with_alt_text(image, alt),
  }
}

/// The image at `url` that failed to load, which shows its alt text after a warning sign, at the size of the text,
/// at most `max_width` wide.
///
/// [`sized_image`] would show the warning sign alone in a [`LOADING_SIDE`] square. With the default fit of
/// [`egui::Image`], the text would be at most as high as the available height, which is 0 below the view in a
/// scroll area, so the image takes the exact size of the text, as a loaded image takes its own size.
pub(crate) fn failed_image<'a>(ui: &Ui, url: &'a str, alt: &str, max_width: f32) -> egui::Image<'a> {
  let size = failed_image_size(ui, alt, max_width);
  with_alt_text(egui::Image::new(url).fit_to_exact_size(size).maintain_aspect_ratio(false), alt)
}

/// The size of the text that egui shows in place of an image that failed to load: a warning sign and the alt text,
/// on one row truncated to `max_width`, in the body font. The job is the one that egui lays out to paint it.
fn failed_image_size(ui: &Ui, alt: &str, max_width: f32) -> Vec2 {
  let font_id = egui::TextStyle::Body.resolve(ui.style());
  let mut job =
    LayoutJob { wrap: TextWrapping::truncate_at_width(max_width), halign: Align::Center, ..Default::default() };
  job.append("⚠️", 0.0, TextFormat::simple(font_id.clone(), Color32::PLACEHOLDER));
  if !alt.is_empty() {
    job.append(alt, ui.spacing().item_spacing.x, TextFormat::simple(font_id, Color32::PLACEHOLDER));
  }
  let size = ui.fonts_mut(|f| f.layout_job(job)).size();
  Vec2::new(size.x.min(max_width), size.y)
}

/// A screen reader reads the alt text, and an image that fails to load shows it in place of the image.
fn with_alt_text<'a>(image: egui::Image<'a>, alt: &str) -> egui::Image<'a> {
  let image = image.show_loading_spinner(true);
  if alt.is_empty() {
    image
  } else {
    image.alt_text(alt)
  }
}

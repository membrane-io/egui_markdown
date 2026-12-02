//! An image without a size shows at the size of its texture, as an `<img>` without a size does in a browser. A
//! wider image shrinks to the available width and keeps its aspect ratio. The available height does not bound it.
#![cfg(feature = "images")]

use egui::load::{ImageLoadResult, ImageLoader, ImagePoll, LoadError, SizeHint};
use egui::{pos2, vec2, Context, Id, RawInput, Rect, UiBuilder, Vec2};
use egui_markdown::{ImageLoad, LinkHandler, MarkdownLabel};

/// A 200 by 100 pixel image, which `image_context` loads.
const PHOTO: &str = "bytes://photo.png";

/// The size of [`PHOTO`] in points.
const PHOTO_SIZE: Vec2 = vec2(200.0, 100.0);

/// Each way to write an image without a size: a markdown image, an `<img>` tag, and a markdown image in a link.
fn unsized_images(url: &str) -> [String; 3] {
  [
    format!("![photo]({url})"),
    format!(r#"<img src="{url}" alt="photo">"#),
    format!("[![photo]({url})](https://site.example)"),
  ]
}

/// A PNG image of `width` by `height` pixels.
fn png(width: u32, height: u32) -> Vec<u8> {
  let image = image::RgbaImage::from_pixel(width, height, image::Rgba([200, 30, 30, 255]));
  let mut bytes = std::io::Cursor::new(Vec::new());
  image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
  bytes.into_inner()
}

/// A context with the image loaders and [`PHOTO`], at `pixels_per_point`. The loader decodes the image on a
/// thread, so the function waits until the image is ready.
fn image_context(pixels_per_point: f32) -> Context {
  let ctx = Context::default();
  ctx.set_pixels_per_point(pixels_per_point);
  egui_extras::install_image_loaders(&ctx);
  ctx.include_bytes(PHOTO, png(200, 100));
  for _ in 0..1000 {
    if matches!(ctx.try_load_image(PHOTO, Default::default()), Ok(ImagePoll::Ready { .. })) {
      return ctx;
    }
    std::thread::sleep(std::time::Duration::from_millis(5));
  }
  panic!("the image did not load");
}

/// The `Ui` that a test shows the label in.
#[derive(Clone, Copy, Debug)]
enum Place {
  /// A 600 by 400 screen.
  Screen,
  /// A `Ui` of this width on the screen.
  Width(f32),
  /// A vertical `ScrollArea` of this height on the screen.
  ScrollArea(f32),
  /// A vertical `ScrollArea` of this height on the screen, with the label 1000 points below its top, out of the
  /// view.
  BelowTheView(f32),
}

/// The size that `show` gives the label of `text` in `place`, and the size that `calculate_size` measures there, on
/// each of three frames. The label has its own id, so the first frame has no cache.
fn sizes_by_frame(ctx: &Context, text: &str, place: Place, hug_content: bool) -> Vec<(Vec2, Vec2)> {
  let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 400.0));
  let id = Id::NULL.with(("image_size", text, format!("{place:?}"), hug_content));
  let mut frames = Vec::new();
  for _ in 0..3 {
    let (mut shown, mut measured) = (Vec2::ZERO, Vec2::ZERO);
    let mut output = ctx.run_ui(RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
      let mut child = ui.new_child(UiBuilder::new().max_rect(screen));
      let mut add = |ui: &mut egui::Ui| {
        let label = MarkdownLabel::new(id, text).hug_content(hug_content);
        measured = label.calculate_size(ui);
        shown = label.show(ui).response.rect.size();
      };
      match place {
        Place::Screen => add(&mut child),
        Place::Width(width) => {
          child.set_max_width(width);
          add(&mut child);
        }
        Place::ScrollArea(height) => {
          egui::ScrollArea::vertical().max_height(height).show(&mut child, add);
        }
        Place::BelowTheView(height) => {
          egui::ScrollArea::vertical().max_height(height).show(&mut child, |ui| {
            ui.add_space(1000.0);
            add(ui);
          });
        }
      }
    });
    output.textures_delta.clear();
    frames.push((shown, measured));
  }
  frames
}

/// The size that `show` gives the label of `text` in `place`, and the size that `calculate_size` measures there,
/// after a few frames. The label hugs its content.
fn sizes(ctx: &Context, text: &str, place: Place) -> (Vec2, Vec2) {
  *sizes_by_frame(ctx, text, place, true).last().unwrap()
}

/// The size that `show` gives the label of `text` in `place`. It also checks that `calculate_size` measures the
/// same size.
fn shown_size(ctx: &Context, text: &str, place: Place) -> Vec2 {
  let (shown, measured) = sizes(ctx, text, place);
  let same = (measured - shown).abs().max_elem() < 0.5;
  assert!(same, "{text:?} in {place:?}: measured {measured:?}, shown {shown:?}");
  shown
}

/// With room for it, an image without a size shows at the size of its texture, in points. It does not stretch to
/// the available size. As in a browser, an image pixel is a point also on a screen with more pixels per point.
#[test]
fn an_image_without_a_size_shows_at_its_natural_size() {
  for pixels_per_point in [1.0, 2.0] {
    let ctx = image_context(pixels_per_point);
    for text in unsized_images(PHOTO) {
      let (shown, _) = sizes(&ctx, &text, Place::Screen);
      assert_eq!(shown, PHOTO_SIZE, "{text:?} at {pixels_per_point} pixels per point");
    }
  }
}

/// An image without a size that is wider than the available width shrinks to it and keeps its aspect ratio.
#[test]
fn an_image_without_a_size_shrinks_to_the_available_width() {
  let ctx = image_context(1.0);
  for text in unsized_images(PHOTO) {
    let (shown, _) = sizes(&ctx, &text, Place::Width(100.0));
    assert_eq!(shown, vec2(100.0, 50.0), "{text:?}");
  }
}

/// The height of a scroll area does not bound an image: the image shows at the same size wherever it is, and the
/// scroll area scrolls to it.
#[test]
fn an_image_without_a_size_is_not_bounded_by_the_height_of_a_scroll_area() {
  let ctx = image_context(1.0);
  for text in unsized_images(PHOTO) {
    let (shown, _) = sizes(&ctx, &text, Place::ScrollArea(50.0));
    assert_eq!(shown, PHOTO_SIZE, "{text:?}");
  }
}

/// `calculate_size` measures an image without a size as tall as `show` shows it, in each place.
#[test]
fn an_image_without_a_size_measures_as_it_shows() {
  let ctx = image_context(1.0);
  for text in unsized_images(PHOTO) {
    for place in [Place::Screen, Place::Width(100.0), Place::ScrollArea(50.0)] {
      shown_size(&ctx, &text, place);
    }
  }
}

/// `calculate_size` measures the size that `show` gives a label that hugs its content, on each frame, also for an
/// image narrower than the available width. On a later frame, the measure culls a block whose size it knows, and
/// the block still counts at its own width, not at the available width. The image has loaded before the first
/// frame.
///
/// `calculate_size` measures the width of the content also for a label that does not hug its content. That label
/// shows its text as wide as the available width, but an image at its own width. `size_and_culling.rs` checks a
/// table, without the `images` feature.
#[test]
fn calculate_size_measures_the_width_of_a_narrow_loaded_image() {
  let ctx = image_context(1.0);
  // Each text, and whether it has a paragraph.
  #[allow(unused_mut)]
  let mut texts = vec![
    (format!("![photo]({PHOTO})"), false),
    (format!(r#"<img src="{PHOTO}" width="80">"#), false),
    (format!("Intro.\n\n![photo]({PHOTO})\n\nOutro."), true),
  ];
  #[cfg(feature = "svg")]
  {
    const SVG: &str = "bytes://badge.svg";
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="80" height="40"/>"#;
    ctx.include_bytes(SVG, svg.as_bytes().to_vec());
    texts.push((format!("![badge]({SVG})"), false));
  }
  for (text, has_paragraph) in &texts {
    let hugging = sizes_by_frame(&ctx, text, Place::Screen, true);
    assert!(hugging[0].0.x < 600.0, "{text:?}: {:?}", hugging[0]);
    for hug_content in [true, false] {
      let frames = if hug_content { hugging.clone() } else { sizes_by_frame(&ctx, text, Place::Screen, false) };
      for (frame, ((shown, measured), (shown_hugging, _))) in frames.into_iter().zip(&hugging).enumerate() {
        let context = format!("{text:?}, hug_content {hug_content}, frame {frame}");
        assert_eq!(measured, *shown_hugging, "{context}: measured, shown when it hugs its content");
        let expected = if hug_content || !has_paragraph { *shown_hugging } else { vec2(600.0, shown_hugging.y) };
        assert_eq!(shown, expected, "{context}: shown");
      }
    }
  }
}

/// An image loader that keeps each `pending://` image loading, with no known size.
struct PendingLoader;

impl ImageLoader for PendingLoader {
  fn id(&self) -> &str {
    concat!(module_path!(), "::PendingLoader")
  }

  fn load(&self, _ctx: &Context, uri: &str, _size_hint: SizeHint) -> ImageLoadResult {
    if uri.starts_with("pending://") {
      Ok(ImagePoll::Pending { size: None })
    } else {
      Err(LoadError::NotSupported)
    }
  }

  fn forget(&self, _uri: &str) {}

  fn forget_all(&self) {}

  fn byte_size(&self) -> usize {
    0
  }
}

/// While it loads, an image without a size takes the 24 point square of its spinner, as an image with a size
/// does in a table cell. It does not fill the available space.
#[test]
fn an_image_without_a_size_takes_a_small_square_while_it_loads() {
  let ctx = image_context(1.0);
  ctx.add_image_loader(std::sync::Arc::new(PendingLoader));
  for text in unsized_images("pending://photo.png") {
    for place in [Place::Screen, Place::ScrollArea(50.0)] {
      assert_eq!(shown_size(&ctx, &text, place), Vec2::splat(24.0), "{text:?} in {place:?}");
    }
  }
}

/// An image loader that keeps each `late://` image loading until `ready` is set, and then gives a 200 by 100
/// pixel image.
#[derive(Default)]
struct LateLoader {
  ready: std::sync::atomic::AtomicBool,
}

impl ImageLoader for LateLoader {
  fn id(&self) -> &str {
    concat!(module_path!(), "::LateLoader")
  }

  fn load(&self, _ctx: &Context, uri: &str, _size_hint: SizeHint) -> ImageLoadResult {
    if !uri.starts_with("late://") {
      Err(LoadError::NotSupported)
    } else if self.ready.load(std::sync::atomic::Ordering::Relaxed) {
      let image = egui::ColorImage::filled([200, 100], egui::Color32::RED);
      Ok(ImagePoll::Ready { image: std::sync::Arc::new(image) })
    } else {
      Ok(ImagePoll::Pending { size: None })
    }
  }

  fn forget(&self, _uri: &str) {}

  fn forget_all(&self) {}

  fn byte_size(&self) -> usize {
    0
  }
}

/// A loading image that a horizontal scroll area has scrolled past still loads. Its spinner is out of the view,
/// but the block across the available width is in it, so the label shows the image again on each frame, and the
/// image takes its size when it loads.
#[test]
fn a_loading_image_left_of_the_view_loads() {
  let ctx = image_context(1.0);
  let loader = std::sync::Arc::new(LateLoader::default());
  ctx.add_image_loader(loader.clone());
  let text = "Intro.\n\n![late](late://a.png)\n\nOutro.";
  let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 400.0));
  let mut heights = Vec::new();
  for frame in 0..5 {
    if frame == 3 {
      loader.ready.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    let mut height = 0.0;
    let mut output = ctx.run_ui(RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
      let mut child = ui.new_child(UiBuilder::new().max_rect(screen));
      let scroll_area = egui::ScrollArea::horizontal().max_width(300.0).horizontal_scroll_offset(100.0);
      scroll_area.show(&mut child, |ui| {
        ui.set_width(900.0);
        height = MarkdownLabel::new(Id::NULL.with("late"), text).show(ui).response.rect.height();
      });
    });
    output.textures_delta.clear();
    heights.push(height);
  }
  assert_eq!(heights[0], heights[2], "the image loads: {heights:?}");
  assert_eq!(heights[4], heights[0] - 24.0 + 100.0, "the image loaded: {heights:?}");
}

/// A texture loader that loads nothing and counts the lookups of each `late://` image, which the label makes each
/// time that it lays out the image. Egui asks it before its own texture loader, which caches a texture once it has
/// it, and so asks the image loader no more.
#[derive(Default)]
struct LookupCounter {
  lookups: std::sync::atomic::AtomicUsize,
}

impl egui::load::TextureLoader for LookupCounter {
  fn id(&self) -> &str {
    concat!(module_path!(), "::LookupCounter")
  }

  fn load(
    &self,
    _ctx: &Context,
    uri: &str,
    _texture_options: egui::TextureOptions,
    _size_hint: SizeHint,
  ) -> egui::load::TextureLoadResult {
    if uri.starts_with("late://") {
      self.lookups.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    Err(LoadError::NotSupported)
  }

  fn forget(&self, _uri: &str) {}

  fn forget_all(&self) {}

  fn byte_size(&self) -> usize {
    0
  }
}

/// A link handler that loads each image, as the default one does, and counts the calls of `load_image`, which the
/// label makes each time that it lays out an image, and only then.
#[derive(Default)]
struct LoadImageCounter {
  calls: std::sync::atomic::AtomicUsize,
}

impl LinkHandler for LoadImageCounter {
  fn load_image(&self, _url: &str) -> ImageLoad {
    self.calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    ImageLoad::Load
  }
}

/// One frame of [`below_the_view`]: the size that `show` gives the label, the size that `calculate_size` measures,
/// the number of lookups of the image in the frame, and the number of calls of [`LinkHandler::load_image`], which
/// counts the layouts of the image.
#[derive(Clone, Copy, Debug)]
struct BelowTheView {
  shown: Vec2,
  measured: Vec2,
  lookups: usize,
  layouts: usize,
}

/// The frames of a label of `text` with a `late://` image that starts to load in the view, on frame 0, and is below
/// the view from frame 1 on, as in a streamed reply that the user scrolled up from. The image loads on frame 3.
fn below_the_view(text: &str, hug_content: bool) -> Vec<BelowTheView> {
  let ctx = image_context(1.0);
  let loader = std::sync::Arc::new(LateLoader::default());
  ctx.add_image_loader(loader.clone());
  let counter = std::sync::Arc::new(LookupCounter::default());
  ctx.add_texture_loader(counter.clone());
  let handler = LoadImageCounter::default();
  let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 400.0));
  let mut frames = Vec::new();
  for frame in 0..6 {
    if frame == 3 {
      loader.ready.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    let offset = if frame == 0 { 1000.0 } else { 0.0 };
    let (mut shown, mut measured) = (Vec2::ZERO, Vec2::ZERO);
    let mut output = ctx.run_ui(RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
      let mut child = ui.new_child(UiBuilder::new().max_rect(screen));
      egui::ScrollArea::vertical().max_height(400.0).vertical_scroll_offset(offset).show(&mut child, |ui| {
        ui.add_space(1000.0);
        let label = MarkdownLabel::new(Id::NULL.with("below"), text).hug_content(hug_content).link_handler(&handler);
        measured = label.calculate_size(ui);
        shown = label.show(ui).response.rect.size();
      });
    });
    output.textures_delta.clear();
    let lookups = counter.lookups.swap(0, std::sync::atomic::Ordering::Relaxed);
    let layouts = handler.calls.swap(0, std::sync::atomic::Ordering::Relaxed);
    frames.push(BelowTheView { shown, measured, lookups, layouts });
  }
  frames
}

/// Check that the label of [`below_the_view`] lays out the image on each frame until it loads, and culls it from
/// the frame after, so that a block does not stay unculled once its image has loaded.
#[track_caller]
fn assert_culled_once_loaded(text: &str, frames: &[BelowTheView]) {
  let lookups: Vec<usize> = frames.iter().map(|frame| frame.lookups).collect();
  assert!(lookups[..4].iter().all(|&n| n > 0), "{text:?}: the label lays out the loading image: {lookups:?}");
  assert_eq!(lookups[4..], [0, 0], "{text:?}: the label culls the loaded image: {lookups:?}");
}

/// An image that starts to load and then scrolls below the view, as in a streamed reply that the user scrolled
/// up from, takes its size when it loads, in a block and in a table cell. The label does not keep the height of
/// its spinner until the image scrolls back into the view, and `calculate_size` measures the same height. Once the
/// image has loaded, the label culls its block again.
#[test]
fn a_loading_image_below_the_view_takes_its_size_when_it_loads() {
  let texts = ["Intro.\n\n![late](late://a.png)\n\nOutro.", "Intro.\n\n| Image |\n| --- |\n| ![late](late://a.png) |"];
  for text in texts {
    let frames = below_the_view(text, false);
    let loading = frames[0].shown.y;
    for (frame, sizes) in frames.iter().enumerate() {
      let expected = if frame < 3 { loading } else { loading - 24.0 + 100.0 };
      assert_eq!((sizes.shown.y, sizes.measured.y), (expected, expected), "{text:?}, frame {frame}: {frames:?}");
    }
    assert_culled_once_loaded(text, &frames);
  }
}

/// An image with one side below the view takes the other side when it loads, from the aspect ratio of the 200 by
/// 100 image: a height of 50 gives a width of 100, and a width of 50 a height of 25. While it loads, the image is
/// a square of the side that the tag gives. `calculate_size` measures the width and the height that `show` gives a
/// label that hugs its content.
#[test]
fn a_loading_image_with_one_side_below_the_view_takes_its_size_when_it_loads() {
  let cases = [
    (r#"<img src="late://a.png" alt="late" height="50">"#, vec2(100.0, 50.0)),
    (r#"<img src="late://a.png" alt="late" width="50">"#, vec2(50.0, 25.0)),
  ];
  for (text, loaded) in cases {
    let frames = below_the_view(text, true);
    for (frame, sizes) in frames.iter().enumerate() {
      let expected = if frame < 3 { Vec2::splat(50.0) } else { loaded };
      assert_eq!((sizes.shown, sizes.measured), (expected, expected), "{text:?}, frame {frame}: {frames:?}");
    }
    assert_culled_once_loaded(text, &frames);
  }
}

/// While an image below the view loads, the label culls its block at the size that it had when the label last laid
/// it out, and lays it out again on the frame that the image loads, so that the image takes its size. The label does
/// not lay out the block on each frame while the image loads: a reply with many images that never load, from a host
/// that does not answer, would lay out each of them on each frame, until egui gives up on them after 30 seconds.
#[test]
fn a_loading_image_below_the_view_is_laid_out_only_when_it_loads() {
  let texts = [
    "Intro.\n\n![late](late://a.png)\n\nOutro.",
    "Intro.\n\n| Image |\n| --- |\n| ![late](late://a.png) |",
    r#"<img src="late://a.png" alt="late" height="50">"#,
  ];
  for text in texts {
    let frames = below_the_view(text, false);
    let layouts: Vec<usize> = frames.iter().map(|frame| frame.layouts).collect();
    assert!(
      layouts[0] > 0 && layouts[3] > 0,
      "{text:?}: the label lays out the image in the view, and when it loads: {layouts:?}"
    );
    assert_eq!(
      [layouts[1], layouts[2], layouts[4], layouts[5]],
      [0; 4],
      "{text:?}: the label culls the image below the view: {layouts:?}"
    );
  }
}

/// An image that fails to load shows its alt text after a warning sign, wider than the square of a loading image,
/// and as tall as the text.
#[test]
fn an_image_that_fails_to_load_shows_its_alt_text() {
  let ctx = image_context(1.0);
  for text in unsized_images("does-not-exist.png") {
    let size = shown_size(&ctx, &text, Place::Screen);
    assert!(size.x > 24.0 && size.y < 24.0, "{text:?}: {size:?}");
  }
}

/// An image that fails to load has the size of its alt text in each place, also below the view in a scroll area,
/// where egui would give it the available height, which is 0 there. `calculate_size` measures the same size.
#[test]
fn an_image_that_fails_to_load_has_its_size_below_the_view() {
  let ctx = image_context(1.0);
  for text in unsized_images("does-not-exist.png") {
    let on_screen = shown_size(&ctx, &text, Place::Screen);
    for place in [Place::ScrollArea(10.0), Place::BelowTheView(400.0)] {
      assert_eq!(shown_size(&ctx, &text, place), on_screen, "{text:?} in {place:?}");
    }
  }
}

/// An SVG without a size shows at the size that the SVG gives, in points, also on a screen with more pixels per
/// point.
#[cfg(feature = "svg")]
#[test]
fn an_svg_without_a_size_shows_at_its_natural_size() {
  const SVG: &str = "bytes://shape.svg";
  let svg =
    r#"<svg xmlns="http://www.w3.org/2000/svg" width="80" height="40"><rect width="80" height="40" fill="red"/></svg>"#;
  for pixels_per_point in [1.0, 2.0] {
    let ctx = image_context(pixels_per_point);
    ctx.include_bytes(SVG, svg.as_bytes().to_vec());
    for text in unsized_images(SVG) {
      assert_eq!(shown_size(&ctx, &text, Place::Screen), vec2(80.0, 40.0), "{text:?} at {pixels_per_point}");
      assert_eq!(shown_size(&ctx, &text, Place::Width(40.0)), vec2(40.0, 20.0), "{text:?} at {pixels_per_point}");
    }
  }
}

/// The size in pixels of each texture of the image at `url`.
#[cfg(feature = "svg")]
fn texture_sizes(ctx: &Context, url: &str) -> Vec<Vec2> {
  let textures = ctx.tex_manager();
  let textures = textures.read();
  let sizes = textures.allocated().filter(|(_, meta)| meta.name == url);
  sizes.map(|(_, meta)| vec2(meta.resolution[0] as f32, meta.resolution[1] as f32)).collect()
}

/// Show each way to write the SVG `svg` without a size, at `pixels_per_point`, and check that it shows at `shown`.
/// Return the sizes in pixels of the textures of the SVG.
#[cfg(feature = "svg")]
fn svg_textures(svg: &str, pixels_per_point: f32, place: Place, shown: Vec2) -> Vec<Vec2> {
  const SVG: &str = "bytes://large.svg";
  let ctx = image_context(pixels_per_point);
  ctx.include_bytes(SVG, svg.as_bytes().to_vec());
  for text in unsized_images(SVG) {
    assert_eq!(shown_size(&ctx, &text, place), shown, "{text:?} at {pixels_per_point}");
  }
  let textures = texture_sizes(&ctx, SVG);
  assert!(!textures.is_empty(), "{svg:?} at {pixels_per_point}: no texture");
  textures
}

/// An SVG larger than the available width rasterizes at most at the size that it shows at, in pixels, also when the
/// SVG is larger than a texture can be.
#[cfg(feature = "svg")]
#[test]
fn a_large_svg_without_a_size_rasterizes_at_most_at_the_size_that_it_shows_at() {
  let svgs = [
    (r#"<svg xmlns="http://www.w3.org/2000/svg" width="5000" height="3000"/>"#, 2.0, vec2(600.0, 360.0)),
    (r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20000 1000"/>"#, 1.0, vec2(600.0, 30.0)),
  ];
  for (svg, pixels_per_point, shown) in svgs {
    for texture in svg_textures(svg, pixels_per_point, Place::Screen, shown) {
      let max = shown * pixels_per_point;
      assert!(texture.x <= max.x && texture.y <= max.y, "{svg:?} at {pixels_per_point}: {texture:?}, shown at {max:?}");
    }
  }
}

/// An SVG wider than the available width rasterizes at the size that it shows at, in pixels, so that egui does not
/// shrink a larger texture.
#[cfg(feature = "svg")]
#[test]
fn a_wide_svg_without_a_size_rasterizes_at_the_size_that_it_shows_at() {
  let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="800" height="400"/>"#;
  for pixels_per_point in [1.0, 2.0] {
    for texture in svg_textures(svg, pixels_per_point, Place::Screen, vec2(600.0, 300.0)) {
      assert_eq!(texture, vec2(600.0, 300.0) * pixels_per_point, "at {pixels_per_point}");
    }
  }
}

/// An SVG that shows taller than a texture can be rasterizes at a smaller size with the same aspect ratio, and still
/// shows at its natural size. In a `Ui` of infinite width, the loader is not asked for a texture larger than a
/// texture can be, which egui does not allow.
#[cfg(feature = "svg")]
#[test]
fn a_tall_svg_without_a_size_rasterizes_within_the_largest_texture() {
  let tall = r#"<svg xmlns="http://www.w3.org/2000/svg" width="600" height="20000"/>"#;
  let large = r#"<svg xmlns="http://www.w3.org/2000/svg" width="5000" height="5000"/>"#;
  let svgs = [
    (tall, Place::Screen, vec2(600.0, 20000.0)),
    (tall, Place::ScrollArea(50.0), vec2(600.0, 20000.0)),
    (large, Place::Width(f32::INFINITY), vec2(5000.0, 5000.0)),
  ];
  let max_side = Context::default().input(|i| i.max_texture_side) as f32;
  for (svg, place, shown) in svgs {
    for texture in svg_textures(svg, 2.0, place, shown) {
      assert!(texture.max_elem() <= max_side, "{svg:?} in {place:?}: {texture:?}, larger than {max_side}");
      let aspect_ratio = texture.x / texture.y;
      assert!((aspect_ratio - shown.x / shown.y).abs() < 0.001, "{svg:?} in {place:?}: {texture:?}");
    }
  }
}

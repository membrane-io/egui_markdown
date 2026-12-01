//! `LinkHandler::load_image` decides which images a label loads.

use egui::load::{ImageLoadResult, ImageLoader, ImagePoll, LoadError, SizeHint};
use egui::{pos2, vec2, Context, Event, Id, OutputCommand, RawInput, Rect, UiBuilder};
#[cfg(feature = "images")]
use egui::{Modifiers, PointerButton, Pos2};
use egui_markdown::{LinkHandler, MarkdownLabel};
#[cfg(feature = "images")]
use std::cell::Cell;
use std::cell::RefCell;
use std::sync::{Arc, Mutex};

const REMOTE: &str = "https://img.example/a.png";

/// Each place where an image URL reaches a label: in a paragraph, in the text, in a table cell, as an `<img>`
/// tag with and without a size, and in a link.
fn image_texts(url: &str) -> Vec<String> {
  let cell = |image: &str| format!("| name |\n|---|\n| {image} |");
  let linked = format!("[![alt]({url})](https://site.example)");
  let sized_tag = format!(r#"<img src="{url}" alt="alt" width="20" height="10">"#);
  vec![
    format!("![alt]({url})"),
    format!("Before ![alt]({url}) after."),
    cell(&format!("![alt]({url})")),
    format!(r#"<img src="{url}" alt="alt">"#),
    sized_tag.clone(),
    cell(&sized_tag),
    linked.clone(),
    cell(&linked),
  ]
}

/// An image loader that records each URI that a texture load asks for. It loads nothing itself: a `bytes://`
/// URI goes on to the other loaders, and any other URI stays pending, so that no test reaches the network.
#[derive(Default)]
struct LoadRecorder {
  uris: Mutex<Vec<String>>,
}

impl LoadRecorder {
  fn uris(&self) -> Vec<String> {
    let mut uris = self.uris.lock().unwrap().clone();
    uris.dedup();
    uris
  }
}

impl ImageLoader for LoadRecorder {
  fn id(&self) -> &str {
    concat!(module_path!(), "::LoadRecorder")
  }

  fn load(&self, _ctx: &Context, uri: &str, _size_hint: SizeHint) -> ImageLoadResult {
    self.uris.lock().unwrap().push(uri.to_owned());
    if uri.starts_with("bytes://") {
      Err(LoadError::NotSupported)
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

/// A PNG image of `width` by `height` pixels.
#[cfg(feature = "images")]
fn png(width: u32, height: u32) -> Vec<u8> {
  let image = image::RgbaImage::from_pixel(width, height, image::Rgba([200, 30, 30, 255]));
  let mut bytes = std::io::Cursor::new(Vec::new());
  image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
  bytes.into_inner()
}

/// A context with a [`LoadRecorder`]. With the `images` feature, it also has the image loaders and a 60 by 60
/// image at `bytes://logo.png`, which is ready before the recorder starts.
fn recording_context() -> (Context, Arc<LoadRecorder>) {
  let ctx = Context::default();
  #[cfg(feature = "images")]
  {
    egui_extras::install_image_loaders(&ctx);
    ctx.include_bytes("bytes://logo.png", png(60, 60));
    let ready = (0..1000).any(|_| {
      let ready = matches!(ctx.try_load_image("bytes://logo.png", Default::default()), Ok(ImagePoll::Ready { .. }));
      if !ready {
        std::thread::sleep(std::time::Duration::from_millis(5));
      }
      ready
    });
    assert!(ready, "the image did not load");
  }
  let recorder = Arc::new(LoadRecorder::default());
  ctx.add_image_loader(recorder.clone());
  (ctx, recorder)
}

/// Run one frame of `f` in a child `Ui` over a 600 by `height` screen. Return the text of each text shape that
/// paints, and the URL of each `OpenUrl` command.
fn frame(
  ctx: &Context,
  height: f32,
  events: Vec<Event>,
  mut f: impl FnMut(&mut egui::Ui),
) -> (Vec<String>, Vec<String>) {
  let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, height));
  let mut output = ctx.run_ui(RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
    let mut child = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 4000.0))));
    f(&mut child);
  });
  output.textures_delta.clear();
  let painted = output
    .shapes
    .iter()
    .filter_map(|clipped| match &clipped.shape {
      egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
      _ => None,
    })
    .collect();
  let urls = output
    .platform_output
    .commands
    .into_iter()
    .filter_map(|command| match command {
      OutputCommand::OpenUrl(open) => Some(open.url),
      _ => None,
    })
    .collect();
  (painted, urls)
}

fn label<'a>(text: &'a str, handler: Option<&'a dyn LinkHandler>) -> MarkdownLabel<'a> {
  let label = MarkdownLabel::new(Id::NULL.with("image_policy"), text).hug_content(true).selectable(false);
  match handler {
    Some(handler) => label.link_handler(handler),
    None => label,
  }
}

/// The URIs that `show`, or `calculate_size` when `measure` is set, asks the loaders for in a few frames.
fn loads(text: &str, handler: Option<&dyn LinkHandler>, measure: bool) -> Vec<String> {
  let (ctx, recorder) = recording_context();
  for _ in 0..3 {
    frame(&ctx, 400.0, Vec::new(), |ui| {
      if measure {
        label(text, handler).calculate_size(ui);
      } else {
        label(text, handler).show(ui);
      }
    });
  }
  recorder.uris()
}

/// A handler that loads no image, and records each click.
#[derive(Default)]
struct BlockImages {
  clicks: RefCell<Vec<(String, String)>>,
}

impl LinkHandler for BlockImages {
  fn load_image(&self, _url: &str) -> bool {
    false
  }

  fn click(&self, text: &str, href: &str, _ui: &mut egui::Ui) -> bool {
    self.clicks.borrow_mut().push((text.to_owned(), href.to_owned()));
    false
  }
}

/// A handler that implements none of its methods.
struct DefaultHandler;

impl LinkHandler for DefaultHandler {}

#[test]
fn a_handler_that_blocks_images_loads_none() {
  let mut loaded = Vec::new();
  for text in image_texts(REMOTE) {
    for measure in [false, true] {
      let uris = loads(&text, Some(&BlockImages::default()), measure);
      if !uris.is_empty() {
        loaded.push(format!("{text:?}, measure {measure}: {uris:?}"));
      }
    }
  }
  assert!(loaded.is_empty(), "{loaded:#?}");
}

/// With no handler, or a handler without `load_image`, the label loads each image, as before. Without the `images`
/// feature, it loads none.
#[test]
fn the_default_loads_every_image() {
  for text in image_texts(REMOTE) {
    for handler in [None, Some(&DefaultHandler as &dyn LinkHandler)] {
      for measure in [false, true] {
        let uris = loads(&text, handler, measure);
        let expected: &[&str] = if cfg!(feature = "images") { &[REMOTE] } else { &[] };
        assert_eq!(uris, expected, "{text:?}, handler {}, measure {measure}", handler.is_some());
      }
    }
  }
}

/// A handler that loads only the images that it bundles.
struct AllowBundled;

impl LinkHandler for AllowBundled {
  fn load_image(&self, url: &str) -> bool {
    url.starts_with("bytes://")
  }
}

#[test]
fn an_allow_list_loads_only_the_allowed_url() {
  let images = format!("![logo](bytes://logo.png)\n\n![remote]({REMOTE})");
  for text in [images.clone(), format!("| a | b |\n|---|---|\n| ![logo](bytes://logo.png) | ![remote]({REMOTE}) |")] {
    for measure in [false, true] {
      let uris = loads(&text, Some(&AllowBundled), measure);
      let expected: &[&str] = if cfg!(feature = "images") { &["bytes://logo.png"] } else { &[] };
      assert_eq!(uris, expected, "{text:?}, measure {measure}");
    }
  }
}

/// A point on the first row of a label, near its left edge.
#[cfg(feature = "images")]
fn on_first_row(rect: Rect) -> Pos2 {
  pos2(rect.left() + 12.0, rect.top() + 6.0)
}

/// A point on the text of the body cell of a table with one header cell and one body cell. The two rows have
/// the same height, and the table has 4 points of space under it.
#[cfg(feature = "images")]
fn on_cell(rect: Rect) -> Pos2 {
  pos2(rect.left() + 12.0, rect.top() + (rect.height() - 4.0) * 0.75)
}

/// Show `text` with `handler`, click at the point that `at` picks from the label rect, and return the painted
/// text, the opened URLs and `link_clicked` of the click.
#[cfg(feature = "images")]
fn click(text: &str, handler: &dyn LinkHandler, at: impl Fn(Rect) -> Pos2) -> (Vec<String>, Vec<String>, bool) {
  let (ctx, _) = recording_context();
  let show = |events| {
    let mut result = (Rect::NOTHING, false);
    let (painted, urls) = frame(&ctx, 400.0, events, |ui| {
      let out = label(text, Some(handler)).show(ui);
      result = (out.response.rect, out.link_clicked);
    });
    (painted, urls, result.0, result.1)
  };
  let (painted, _, rect, _) = show(Vec::new());
  let pos = at(rect);
  show(vec![Event::PointerMoved(pos)]);
  let button =
    |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
  show(vec![button(true)]);
  let (_, urls, _, link_clicked) = show(vec![button(false)]);
  (painted, urls, link_clicked)
}

/// A blocked image shows as a link with its alt text, or with its URL when the alt text is empty. A click calls the
/// handler with the URL of the image, and opens it. A blocked image in a link links to the link.
#[cfg(feature = "images")]
#[test]
fn a_blocked_image_is_a_link_to_the_image() {
  let cell = |image: &str| format!("| name |\n|---|\n| {image} |");
  let site = "https://site.example";
  for (text, at, link_text, href) in [
    (format!("![alt]({REMOTE})"), on_first_row as fn(Rect) -> Pos2, "alt", REMOTE),
    (format!("![]({REMOTE})"), on_first_row, REMOTE, REMOTE),
    (format!(r#"<img src="{REMOTE}" alt="alt" width="20" height="10">"#), on_first_row, "alt", REMOTE),
    (cell(&format!("![alt]({REMOTE})")), on_cell, "alt", REMOTE),
    (cell(&format!(r#"<img src="{REMOTE}" alt="alt" width="20">"#)), on_cell, "alt", REMOTE),
    (format!("[![alt]({REMOTE})]({site})"), on_first_row, "alt", site),
    (cell(&format!("[![alt]({REMOTE})]({site})")), on_cell, "alt", site),
  ] {
    let handler = BlockImages::default();
    let (painted, urls, link_clicked) = click(&text, &handler, at);
    assert!(painted.iter().any(|painted| painted == link_text), "{text:?}: {painted:?}");
    assert_eq!(*handler.clicks.borrow(), [(link_text.to_owned(), href.to_owned())], "{text:?}");
    assert_eq!(urls, [href], "{text:?}");
    assert!(link_clicked, "{text:?}");
  }
}

/// `calculate_size` measures a blocked image as tall as `show` shows it, in the text and in a table cell. The width
/// of a table is the available width in `calculate_size`, so the widths can differ.
#[test]
fn a_blocked_image_measures_as_it_shows() {
  for text in image_texts(REMOTE) {
    let (ctx, _) = recording_context();
    let handler = BlockImages::default();
    let mut measured = egui::Vec2::ZERO;
    let mut shown = egui::Vec2::ZERO;
    for _ in 0..2 {
      frame(&ctx, 400.0, Vec::new(), |ui| {
        measured = label(&text, Some(&handler)).calculate_size(ui);
        shown = label(&text, Some(&handler)).show(ui).response.rect.size();
      });
    }
    assert!((measured.y - shown.y).abs() < 0.5, "{text:?}: measured {measured:?}, shown {shown:?}");
  }
}

/// A handler whose answer changes with its `id`.
#[cfg(feature = "images")]
#[derive(Default)]
struct LoadOnRequest {
  load: Cell<bool>,
}

#[cfg(feature = "images")]
impl LinkHandler for LoadOnRequest {
  fn load_image(&self, _url: &str) -> bool {
    self.load.get()
  }

  fn id(&self) -> u64 {
    u64::from(self.load.get())
  }
}

/// The height of the label of `text` with `handler` in a few frames on a 200 point tall screen.
#[cfg(feature = "images")]
fn height(ctx: &Context, text: &str, handler: &dyn LinkHandler) -> f32 {
  let mut height = 0.0;
  for _ in 0..3 {
    frame(ctx, 200.0, Vec::new(), |ui| height = label(text, Some(handler)).show(ui).response.rect.height());
  }
  height
}

/// When the handler changes its answer and its `id`, the label lays out again: the text, a table cell, and a block
/// below the screen, whose height the label caches.
#[cfg(feature = "images")]
#[test]
fn a_new_handler_id_lays_out_the_images_again() {
  let image = "![logo](bytes://logo.png)";
  let table = format!("| name |\n|---|\n| {image} |");
  for text in [image.to_owned(), table.clone(), format!("{}{image}\n\n{table}", "Line.\n\n".repeat(40))] {
    let (ctx, recorder) = recording_context();
    let handler = LoadOnRequest::default();
    let blocked = height(&ctx, &text, &handler);
    assert!(recorder.uris().is_empty(), "{text:?}: {:?}", recorder.uris());

    handler.load.set(true);
    let loaded = height(&ctx, &text, &handler);
    assert_eq!(recorder.uris(), ["bytes://logo.png"], "{text:?}");
    assert!(loaded > blocked + 20.0, "{text:?}: blocked {blocked}, loaded {loaded}");

    let (fresh_ctx, _) = recording_context();
    let fresh = height(&fresh_ctx, &text, &LoadOnRequest { load: Cell::new(true) });
    assert_eq!(loaded, fresh, "{text:?}");
  }
}

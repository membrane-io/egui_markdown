//! `LinkHandler::load_image` decides which images a label loads, and what it shows for the others.

use egui::load::{ImageLoadResult, ImageLoader, ImagePoll, LoadError, SizeHint};
use egui::{pos2, vec2, Context, Event, Id, OutputCommand, RawInput, Rect, UiBuilder};
#[cfg(feature = "images")]
use egui::{Color32, Modifiers, PointerButton, Pos2};
use egui_markdown::{ImageLoad, LinkHandler, MarkdownLabel};
#[cfg(feature = "images")]
use std::cell::Cell;
use std::cell::RefCell;
use std::sync::{Arc, Mutex};

const REMOTE: &str = "https://img.example/a.png";

/// The site of a link, around an image or next to it.
const SITE: &str = "https://site.example";

const ANSWERS: [ImageLoad; 3] = [ImageLoad::Load, ImageLoad::Link, ImageLoad::Text];

/// A table with one header cell and one body cell that holds `content`.
fn cell(content: &str) -> String {
  format!("| name |\n|---|\n| {content} |")
}

/// Each place where an image URL that is not in a link reaches a label: in a paragraph, in the text, in a table
/// cell, next to a link in a table cell, as an `<img>` tag with and without a size, with no alt text, and below the
/// screen, where the label culls the block after the first frame.
fn unlinked_texts(url: &str) -> Vec<String> {
  let image = format!("![alt]({url})");
  let tag = format!(r#"<img src="{url}" alt="alt">"#);
  let sized_tag = format!(r#"<img src="{url}" alt="alt" width="20" height="10">"#);
  let below = "Line.\n\n".repeat(60);
  vec![
    image.clone(),
    format!("Before {image} after."),
    format!("![]({url})"),
    tag.clone(),
    sized_tag.clone(),
    cell(&image),
    cell(&format!("a {image} b")),
    cell(&format!("{image} and [lnk]({SITE})")),
    cell(&format!("![]({url})")),
    cell(&tag),
    cell(&sized_tag),
    format!("{below}{image}"),
    format!("{below}{}", cell(&image)),
  ]
}

/// Each place where an image URL in a link reaches a label.
fn linked_texts(url: &str) -> Vec<String> {
  let linked = format!("[![alt]({url})]({SITE})");
  vec![linked.clone(), cell(&linked), format!("{}{linked}", "Line.\n\n".repeat(60))]
}

fn image_texts(url: &str) -> Vec<String> {
  let mut texts = unlinked_texts(url);
  texts.extend(linked_texts(url));
  texts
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

/// A handler that gives `answer` for each image. It records the URL of each call of `load_image`, and the href of
/// each call of its other methods, with the name of the method.
struct Recording {
  answer: ImageLoad,
  asked: RefCell<Vec<String>>,
  calls: RefCell<Vec<(&'static str, String)>>,
  clicks: RefCell<Vec<(String, String)>>,
}

impl Recording {
  fn new(answer: ImageLoad) -> Self {
    Self { answer, asked: RefCell::default(), calls: RefCell::default(), clicks: RefCell::default() }
  }

  fn record(&self, method: &'static str, href: &str) {
    self.calls.borrow_mut().push((method, href.to_owned()));
  }

  /// The methods, other than `load_image`, that received `href`, sorted and once each.
  #[cfg(feature = "images")]
  fn methods_with(&self, href: &str) -> Vec<&'static str> {
    let mut methods: Vec<_> = self.calls.borrow().iter().filter(|(_, h)| h == href).map(|(m, _)| *m).collect();
    methods.sort_unstable();
    methods.dedup();
    methods
  }
}

impl LinkHandler for Recording {
  fn link_style(&self, href: &str) -> Option<egui_markdown::LinkStyle> {
    self.record("link_style", href);
    None
  }

  fn hover_text(&self, href: &str) -> Option<String> {
    self.record("hover_text", href);
    None
  }

  fn click(&self, text: &str, href: &str, _ui: &mut egui::Ui) -> bool {
    self.record("click", href);
    self.clicks.borrow_mut().push((text.to_owned(), href.to_owned()));
    false
  }

  fn layout_link(
    &self,
    _ui: &egui::Ui,
    _text: &str,
    href: &str,
    _job: &mut egui::text::LayoutJob,
    _font: &egui::FontId,
    _color: egui::Color32,
  ) -> bool {
    self.record("layout_link", href);
    false
  }

  fn inline_widget_size(&self, href: &str, _font: &egui::FontId) -> Option<egui::Vec2> {
    self.record("inline_widget_size", href);
    None
  }

  fn paint_inline_widget(
    &self,
    _ui: &mut egui::Ui,
    _text: &str,
    href: &str,
    _font: &egui::FontId,
    _rows: &[egui_markdown::InlineWidgetRow],
  ) {
    self.record("paint_inline_widget", href);
  }

  fn is_block_widget(&self, href: &str) -> bool {
    self.record("is_block_widget", href);
    false
  }

  fn block_widget(&self, _ui: &mut egui::Ui, _text: &str, href: &str) -> Option<egui::Response> {
    self.record("block_widget", href);
    None
  }

  fn load_image(&self, url: &str) -> ImageLoad {
    self.asked.borrow_mut().push(url.to_owned());
    self.answer
  }
}

/// A handler that implements none of its methods.
struct DefaultHandler;

impl LinkHandler for DefaultHandler {}

/// Only `ImageLoad::Load` loads an image, in each place, in `show` and in `calculate_size`. Without the `images`
/// feature, the label loads none.
#[test]
fn only_load_loads_an_image() {
  let mut wrong = Vec::new();
  for answer in ANSWERS {
    for text in image_texts(REMOTE) {
      for measure in [false, true] {
        let uris = loads(&text, Some(&Recording::new(answer)), measure);
        let expected: &[&str] = if cfg!(feature = "images") && answer == ImageLoad::Load { &[REMOTE] } else { &[] };
        if uris != expected {
          wrong.push(format!("{answer:?}, {text:?}, measure {measure}: {uris:?}"));
        }
      }
    }
  }
  assert!(wrong.is_empty(), "{wrong:#?}");
}

/// With no handler, or a handler without `load_image`, the label loads each image, as before. Without the `images`
/// feature, it loads none.
#[test]
fn the_default_loads_every_image() {
  assert_eq!(ImageLoad::default(), ImageLoad::Load);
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
  fn load_image(&self, url: &str) -> ImageLoad {
    if url.starts_with("bytes://") {
      ImageLoad::Load
    } else {
      ImageLoad::Text
    }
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

/// The primary click, the click with the command key and the middle click, which each open a link.
#[cfg(feature = "images")]
const CLICKS: [(PointerButton, Modifiers); 3] = [
  (PointerButton::Primary, Modifiers::NONE),
  (PointerButton::Primary, Modifiers::COMMAND),
  (PointerButton::Middle, Modifiers::NONE),
];

/// What a click on a label shows and does.
#[cfg(feature = "images")]
struct Clicked {
  painted: Vec<String>,
  urls: Vec<String>,
  link_clicked: bool,
}

/// Show `text` with `handler`, click with `button` and `modifiers` at the point that `at` picks from the label
/// rect, and return what the label painted and what the click did.
#[cfg(feature = "images")]
fn click(
  text: &str,
  handler: &dyn LinkHandler,
  (button, modifiers): (PointerButton, Modifiers),
  at: impl Fn(Rect) -> Pos2,
) -> Clicked {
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
  let button = |pressed| Event::PointerButton { pos, button, pressed, modifiers };
  show(vec![button(true)]);
  let (_, urls, _, link_clicked) = show(vec![button(false)]);
  Clicked { painted, urls, link_clicked }
}

/// `ImageLoad::Link` shows an image as a link with its alt text, or with its URL when the alt text is empty, as
/// before. A click calls the handler with the URL of the image, and opens it. An image in a link links to the link,
/// and shows the href of the link when the alt text is empty.
#[cfg(feature = "images")]
#[test]
fn link_shows_a_link_to_the_image() {
  for (text, at, link_text, href) in [
    (format!("![alt]({REMOTE})"), on_first_row as fn(Rect) -> Pos2, "alt", REMOTE),
    (format!("![]({REMOTE})"), on_first_row, REMOTE, REMOTE),
    (format!(r#"<img src="{REMOTE}" alt="alt" width="20" height="10">"#), on_first_row, "alt", REMOTE),
    (cell(&format!("![alt]({REMOTE})")), on_cell, "alt", REMOTE),
    (cell(&format!(r#"<img src="{REMOTE}" alt="alt" width="20">"#)), on_cell, "alt", REMOTE),
    (format!("[![alt]({REMOTE})]({SITE})"), on_first_row, "alt", SITE),
    (cell(&format!("[![alt]({REMOTE})]({SITE})")), on_cell, "alt", SITE),
    (format!("[![]({REMOTE})]({SITE})"), on_first_row, SITE, SITE),
    (cell(&format!("[![]({REMOTE})]({SITE})")), on_cell, SITE, SITE),
  ] {
    for button in CLICKS {
      let handler = Recording::new(ImageLoad::Link);
      let clicked = click(&text, &handler, button, at);
      assert!(clicked.painted.iter().any(|painted| painted == link_text), "{text:?}: {:?}", clicked.painted);
      assert_eq!(*handler.clicks.borrow(), [(link_text.to_owned(), href.to_owned())], "{text:?}, {button:?}");
      assert_eq!(clicked.urls, [href], "{text:?}, {button:?}");
      assert!(clicked.link_clicked, "{text:?}, {button:?}");
    }
  }
}

/// `ImageLoad::Text` shows an image that is not in a link as plain text: its alt text, or its URL when the alt text
/// is empty. A click calls no handler method and opens nothing.
#[cfg(feature = "images")]
#[test]
fn text_shows_plain_text_that_a_click_does_not_open() {
  for (text, at, shown) in [
    (format!("![alt]({REMOTE})"), on_first_row as fn(Rect) -> Pos2, "alt"),
    (format!("![]({REMOTE})"), on_first_row, REMOTE),
    (format!(r#"<img src="{REMOTE}" alt="alt" width="20" height="10">"#), on_first_row, "alt"),
    (cell(&format!("![alt]({REMOTE})")), on_cell, "alt"),
    (cell(&format!("![]({REMOTE})")), on_cell, REMOTE),
    (cell(&format!(r#"<img src="{REMOTE}" alt="alt" width="20">"#)), on_cell, "alt"),
    (cell(&format!("![alt]({REMOTE}) after")), on_cell, "alt after"),
  ] {
    for button in CLICKS {
      let handler = Recording::new(ImageLoad::Text);
      let clicked = click(&text, &handler, button, at);
      assert!(clicked.painted.iter().any(|painted| painted == shown), "{text:?}: {:?}", clicked.painted);
      assert!(handler.calls.borrow().is_empty(), "{text:?}, {button:?}: {:?}", handler.calls.borrow());
      assert!(clicked.urls.is_empty(), "{text:?}, {button:?}: {:?}", clicked.urls);
      assert!(!clicked.link_clicked, "{text:?}, {button:?}");
      assert!(handler.asked.borrow().iter().all(|url| url == REMOTE), "{text:?}: {:?}", handler.asked.borrow());
    }
  }
}

/// Move the pointer over each part of the label of `text`, click on its first row and on its table cell, and
/// return the URLs that the clicks opened.
#[cfg(feature = "images")]
fn hover_and_click(text: &str, handler: &dyn LinkHandler, interactable: bool) -> Vec<String> {
  let (ctx, _) = recording_context();
  let opened = RefCell::new(Vec::new());
  let show = |events| {
    let mut rect = Rect::NOTHING;
    let (_, urls) = frame(&ctx, 400.0, events, |ui| {
      rect = label(text, Some(handler)).interactable(interactable).show(ui).response.rect;
    });
    opened.borrow_mut().extend(urls);
    rect
  };
  let rect = show(Vec::new());
  let mut points = Vec::new();
  let mut y = rect.top() + 2.0;
  while y < rect.bottom().min(400.0) {
    points.extend([4.0, 12.0, 40.0].map(|x| pos2(rect.left() + x, y)));
    y += 6.0;
  }
  for pos in points {
    show(vec![Event::PointerMoved(pos)]);
  }
  for pos in [on_first_row(rect), on_cell(rect)] {
    for (button, modifiers) in CLICKS {
      show(vec![Event::PointerMoved(pos)]);
      show(vec![Event::PointerButton { pos, button, pressed: true, modifiers }]);
      show(vec![Event::PointerButton { pos, button, pressed: false, modifiers }]);
    }
  }
  opened.into_inner()
}

/// With `ImageLoad::Text`, no handler method but `load_image` sees the URL of an image, in the text, in a table
/// cell, next to a link in a table cell, in a culled block, after hover and clicks, and when the label is not
/// interactable. A click opens no URL but the href of a link next to the image.
#[cfg(feature = "images")]
#[test]
fn text_passes_the_url_to_no_other_method() {
  for text in unlinked_texts(REMOTE) {
    for interactable in [true, false] {
      let handler = Recording::new(ImageLoad::Text);
      let opened = hover_and_click(&text, &handler, interactable);
      let calls = handler.calls.borrow();
      assert!(calls.iter().all(|(_, href)| href == SITE), "{text:?}, {interactable}: {calls:?}");
      let clicks = handler.clicks.borrow();
      assert!(clicks.iter().all(|click| *click == ("lnk".to_owned(), SITE.to_owned())), "{text:?}: {clicks:?}");
      assert!(opened.iter().all(|url| url == SITE), "{text:?}, {interactable}: {opened:?}");
      assert!(handler.asked.borrow().contains(&REMOTE.to_owned()), "{text:?}");
    }
  }
}

/// With `ImageLoad::Link`, the URL of the image reaches the methods that the trait docs name. In the text: only
/// `hover_text` and `click`. In a table cell, the link is a link in the cell: it also reaches `link_style`,
/// `is_block_widget`, `inline_widget_size` and `layout_link`, also when the label is not interactable.
#[cfg(feature = "images")]
#[test]
fn link_passes_the_url_to_the_documented_methods() {
  let in_cell = ["click", "hover_text", "inline_widget_size", "is_block_widget", "layout_link", "link_style"];
  let cell_layout = ["inline_widget_size", "is_block_widget", "layout_link", "link_style"];
  for (text, interactable, expected) in [
    (format!("![alt]({REMOTE})"), true, &["click", "hover_text"][..]),
    (format!("![alt]({REMOTE})"), false, &[][..]),
    (cell(&format!("![alt]({REMOTE})")), true, &in_cell[..]),
    (cell(&format!("![alt]({REMOTE})")), false, &cell_layout[..]),
  ] {
    let handler = Recording::new(ImageLoad::Link);
    let opened = hover_and_click(&text, &handler, interactable);
    assert_eq!(handler.methods_with(REMOTE), expected, "{text:?}, {interactable}");
    assert_eq!(!opened.is_empty(), interactable, "{text:?}, {interactable}: {opened:?}");
    assert!(opened.iter().all(|url| url == REMOTE), "{text:?}: {opened:?}");
  }
}

/// An image in a link that the label does not load is part of the link, with `ImageLoad::Link` and with
/// `ImageLoad::Text`: it shows the alt text as a link to the href of the link. A click calls the handler with that
/// href and opens it, and no method but `load_image` sees the URL of the image.
#[cfg(feature = "images")]
#[test]
fn an_image_in_a_link_is_part_of_the_link() {
  for answer in [ImageLoad::Link, ImageLoad::Text] {
    for (text, at) in [
      (format!("[![alt]({REMOTE})]({SITE})"), on_first_row as fn(Rect) -> Pos2),
      (cell(&format!("[![alt]({REMOTE})]({SITE})")), on_cell),
    ] {
      for button in CLICKS {
        let handler = Recording::new(answer);
        let clicked = click(&text, &handler, button, at);
        assert!(clicked.painted.iter().any(|painted| painted == "alt"), "{text:?}: {:?}", clicked.painted);
        assert_eq!(*handler.clicks.borrow(), [("alt".to_owned(), SITE.to_owned())], "{answer:?}, {text:?}");
        assert_eq!(clicked.urls, [SITE], "{answer:?}, {text:?}");
        assert!(clicked.link_clicked, "{answer:?}, {text:?}");
        assert!(handler.methods_with(REMOTE).is_empty(), "{answer:?}, {text:?}: {:?}", handler.calls.borrow());
      }
    }
  }
}

/// `calculate_size` measures an image that the label does not load as tall as `show` shows it, in each place. The
/// widths can differ: in `calculate_size`, a table and an image block that shows as a link or as text, such as
/// `![alt](url)`, take the available width, as an image does without the `images` feature.
#[test]
fn an_image_that_does_not_load_measures_as_it_shows() {
  for answer in [ImageLoad::Link, ImageLoad::Text] {
    for text in image_texts(REMOTE) {
      let (ctx, _) = recording_context();
      let handler = Recording::new(answer);
      let mut measured = egui::Vec2::ZERO;
      let mut shown = egui::Vec2::ZERO;
      for _ in 0..2 {
        frame(&ctx, 400.0, Vec::new(), |ui| {
          measured = label(&text, Some(&handler)).calculate_size(ui);
          shown = label(&text, Some(&handler)).show(ui).response.rect.size();
        });
      }
      assert!((measured.y - shown.y).abs() < 0.5, "{answer:?}, {text:?}: measured {measured:?}, shown {shown:?}");
    }
  }
}

/// A handler that loads the images after a request, and gives `blocked` before. Its `id` changes with its answer.
#[cfg(feature = "images")]
struct LoadOnRequest {
  blocked: ImageLoad,
  load: Cell<bool>,
}

#[cfg(feature = "images")]
impl LinkHandler for LoadOnRequest {
  fn load_image(&self, _url: &str) -> ImageLoad {
    if self.load.get() {
      ImageLoad::Load
    } else {
      self.blocked
    }
  }

  fn id(&self) -> u64 {
    if self.load.get() {
      0
    } else {
      1 + self.blocked as u64
    }
  }
}

/// The height of the label of `text` with `handler` in a few frames on a 200 point tall screen, and the text that
/// it painted in the last frame.
#[cfg(feature = "images")]
fn shown(ctx: &Context, text: &str, handler: &dyn LinkHandler) -> (f32, Vec<String>) {
  let mut height = 0.0;
  let mut painted = Vec::new();
  for _ in 0..3 {
    painted = frame(ctx, 200.0, Vec::new(), |ui| height = label(text, Some(handler)).show(ui).response.rect.height()).0;
  }
  (height, painted)
}

/// When the handler changes its answer and its `id`, the label lays out again: the text, a table cell, and a block
/// below the screen, whose height the label caches. The same is true from `ImageLoad::Link` to `ImageLoad::Text`.
#[cfg(feature = "images")]
#[test]
fn a_new_answer_and_id_lay_out_the_images_again() {
  let image = "![logo](bytes://logo.png)";
  let table = cell(image);
  for blocked in [ImageLoad::Link, ImageLoad::Text] {
    for text in [image.to_owned(), table.clone(), format!("{}{image}\n\n{table}", "Line.\n\n".repeat(40))] {
      let (ctx, recorder) = recording_context();
      let handler = LoadOnRequest { blocked, load: Cell::new(false) };
      let (before, _) = shown(&ctx, &text, &handler);
      assert!(recorder.uris().is_empty(), "{blocked:?}, {text:?}: {:?}", recorder.uris());

      handler.load.set(true);
      let (loaded, _) = shown(&ctx, &text, &handler);
      assert_eq!(recorder.uris(), ["bytes://logo.png"], "{blocked:?}, {text:?}");
      assert!(loaded > before + 20.0, "{blocked:?}, {text:?}: before {before}, loaded {loaded}");

      let (fresh_ctx, _) = recording_context();
      let (fresh, _) = shown(&fresh_ctx, &text, &LoadOnRequest { blocked, load: Cell::new(true) });
      assert_eq!(loaded, fresh, "{blocked:?}, {text:?}");
    }
  }

  // From a link to plain text: the label shows the alt text in the text color, not in the link color.
  let (ctx, _) = recording_context();
  let mut colors = Vec::new();
  for answer in [ImageLoad::Link, ImageLoad::Text] {
    let handler = Fixed(answer);
    let mut color = None;
    for _ in 0..2 {
      color = text_color(&ctx, image, &handler, "logo");
    }
    colors.push(color);
  }
  assert!(colors.iter().all(Option::is_some), "{colors:?}");
  assert_ne!(colors[0], colors[1], "{colors:?}");
}

/// A handler that gives one answer for each image, with an id for each answer.
#[cfg(feature = "images")]
struct Fixed(ImageLoad);

#[cfg(feature = "images")]
impl LinkHandler for Fixed {
  fn load_image(&self, _url: &str) -> ImageLoad {
    self.0
  }

  fn id(&self) -> u64 {
    self.0 as u64 + 1
  }
}

/// The color of the first glyph of the text shape that paints `wanted`.
#[cfg(feature = "images")]
fn text_color(ctx: &Context, text: &str, handler: &dyn LinkHandler, wanted: &str) -> Option<Color32> {
  let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 400.0));
  let mut output = ctx.run_ui(RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
    label(text, Some(handler)).show(ui);
  });
  output.textures_delta.clear();
  output.shapes.iter().find_map(|clipped| match &clipped.shape {
    egui::Shape::Text(shape) if shape.galley.text() == wanted => {
      let color = shape.galley.job.sections.first().map(|section| section.format.color).unwrap_or(shape.fallback_color);
      Some(if color == Color32::PLACEHOLDER { shape.fallback_color } else { color })
    }
    _ => None,
  })
}

/// While a reply streams, `heal` gives an image an empty URL until its URL is complete, and the label asks the
/// handler about the empty URL. A reference-style image has each part of its URL while its definition streams.
/// `ImageLoad::Link` and `ImageLoad::Text` load no image at any point of the stream, and with `ImageLoad::Text`, no
/// other method sees any URL.
#[cfg(feature = "images")]
#[test]
fn a_streamed_image_loads_only_with_load() {
  // `heal` holds back the last row of a table until its line ends.
  let body = format!("Intro\n\n![alt]({REMOTE})\n\nEnd.");
  for full in [body, format!("{}\n", cell(&format!("![alt]({REMOTE})")))] {
    for answer in ANSWERS {
      let (ctx, recorder) = recording_context();
      let handler = Recording::new(answer);
      let mut painted_alt = false;
      for end in (0..=full.len()).filter(|end| full.is_char_boundary(*end)) {
        let healed = egui_markdown::heal(&full[..end]).into_owned();
        let (painted, _) = frame(&ctx, 400.0, Vec::new(), |ui| {
          label(&healed, Some(&handler)).show(ui);
        });
        painted_alt |= painted.iter().any(|painted| painted.contains("alt"));
      }
      let uris = recorder.uris();
      match answer {
        ImageLoad::Load => assert!(uris.contains(&REMOTE.to_owned()), "{full:?}: {uris:?}"),
        _ => assert!(uris.is_empty(), "{answer:?}, {full:?}: {uris:?}"),
      }
      if answer == ImageLoad::Text {
        assert!(handler.calls.borrow().is_empty(), "{full:?}: {:?}", handler.calls.borrow());
      }
      if answer != ImageLoad::Load {
        assert!(painted_alt, "{answer:?}, {full:?}");
      }
      let asked = handler.asked.borrow();
      assert!(asked.contains(&REMOTE.to_owned()), "{answer:?}, {full:?}: {asked:?}");
    }
  }
  let healed = egui_markdown::heal("![alt](https://img.ex");
  let handler = Recording::new(ImageLoad::Text);
  let (ctx, _) = recording_context();
  frame(&ctx, 400.0, Vec::new(), |ui| {
    label(&healed, Some(&handler)).show(ui);
  });
  assert!(handler.asked.borrow().iter().any(String::is_empty), "{healed:?}: {:?}", handler.asked.borrow());

  // A reference-style image has the URL of its definition, so the label asks about each part of the URL while the
  // definition streams, such as `https://img.example`. With `ImageLoad::Load`, the label loads each part.
  let full = format!("![alt][r]\n\n[r]: {REMOTE}");
  for answer in [ImageLoad::Load, ImageLoad::Text] {
    let (ctx, recorder) = recording_context();
    let handler = Recording::new(answer);
    for end in 0..=full.len() {
      let healed = egui_markdown::heal(&full[..end]).into_owned();
      frame(&ctx, 400.0, Vec::new(), |ui| {
        label(&healed, Some(&handler)).show(ui);
      });
    }
    let asked = handler.asked.borrow();
    assert!(asked.iter().any(|url| url == "https://img.example"), "{answer:?}: {asked:?}");
    assert!(asked.contains(&REMOTE.to_owned()), "{answer:?}: {asked:?}");
    let partial = recorder.uris().contains(&"https://img.example".to_owned());
    assert_eq!(partial, answer == ImageLoad::Load, "{answer:?}: {:?}", recorder.uris());
  }
}

/// How a [`TextRecording`] shows a link.
#[cfg(feature = "images")]
#[derive(Clone, Copy, Debug)]
enum Widget {
  None,
  Inline,
  Block,
}

/// A handler that gives `answer` for each image, and shows each link as `widget`. It records the text and the href
/// of each call of its other methods.
#[cfg(feature = "images")]
struct TextRecording {
  answer: ImageLoad,
  widget: Widget,
  asked: RefCell<Vec<String>>,
  calls: RefCell<Vec<String>>,
}

#[cfg(feature = "images")]
impl TextRecording {
  fn new(answer: ImageLoad, widget: Widget) -> Self {
    Self { answer, widget, asked: RefCell::default(), calls: RefCell::default() }
  }

  fn record(&self, method: &str, text: &str, href: &str) {
    self.calls.borrow_mut().push(format!("{method}({text:?}, {href:?})"));
  }
}

#[cfg(feature = "images")]
impl LinkHandler for TextRecording {
  fn link_style(&self, href: &str) -> Option<egui_markdown::LinkStyle> {
    self.record("link_style", "", href);
    None
  }

  fn hover_text(&self, href: &str) -> Option<String> {
    self.record("hover_text", "", href);
    None
  }

  fn click(&self, text: &str, href: &str, _ui: &mut egui::Ui) -> bool {
    self.record("click", text, href);
    false
  }

  fn layout_link(
    &self,
    _ui: &egui::Ui,
    text: &str,
    href: &str,
    _job: &mut egui::text::LayoutJob,
    _font: &egui::FontId,
    _color: Color32,
  ) -> bool {
    self.record("layout_link", text, href);
    false
  }

  fn inline_widget_size(&self, href: &str, _font: &egui::FontId) -> Option<egui::Vec2> {
    self.record("inline_widget_size", "", href);
    matches!(self.widget, Widget::Inline).then_some(vec2(20.0, 12.0))
  }

  fn paint_inline_widget(
    &self,
    _ui: &mut egui::Ui,
    text: &str,
    href: &str,
    _font: &egui::FontId,
    _rows: &[egui_markdown::InlineWidgetRow],
  ) {
    self.record("paint_inline_widget", text, href);
  }

  fn is_block_widget(&self, href: &str) -> bool {
    self.record("is_block_widget", "", href);
    matches!(self.widget, Widget::Block)
  }

  fn block_widget(&self, _ui: &mut egui::Ui, text: &str, href: &str) -> Option<egui::Response> {
    self.record("block_widget", text, href);
    None
  }

  fn load_image(&self, url: &str) -> ImageLoad {
    self.asked.borrow_mut().push(url.to_owned());
    self.answer
  }
}

/// What a user and a screen reader can get from a label.
#[cfg(feature = "images")]
#[derive(Default)]
struct Seen {
  painted: Vec<String>,
  opened: Vec<String>,
  copied: Vec<String>,
  access: String,
}

/// Show `text` in a selectable label with `handler`, move the pointer over it, click on it with each button, select
/// all of it and copy the selection. Return what the label painted, opened and copied, and its accessibility tree.
#[cfg(feature = "images")]
fn exercise(text: &str, handler: &dyn LinkHandler, interactable: bool) -> Seen {
  let (ctx, _) = recording_context();
  ctx.enable_accesskit();
  let mut seen = Seen::default();
  let mut time = 0.0;
  let mut show = |events: Vec<Event>, seen: &mut Seen| {
    time += 0.1;
    let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 400.0));
    let mut rect = Rect::NOTHING;
    let input = RawInput { screen_rect: Some(screen), events, time: Some(time), ..Default::default() };
    let mut output = ctx.run_ui(input, |ui| {
      let mut child = ui.new_child(UiBuilder::new().max_rect(screen));
      let label = MarkdownLabel::new(Id::NULL.with("image_policy"), text).hug_content(true);
      rect = label.interactable(interactable).link_handler(handler).show(&mut child).response.rect;
    });
    output.textures_delta.clear();
    for clipped in &output.shapes {
      if let egui::Shape::Text(shape) = &clipped.shape {
        seen.painted.push(shape.galley.text().to_owned());
      }
    }
    if let Some(update) = &output.platform_output.accesskit_update {
      seen.access.push_str(&format!("{update:?}"));
    }
    for command in output.platform_output.commands {
      match command {
        OutputCommand::OpenUrl(open) => seen.opened.push(open.url),
        OutputCommand::CopyText(copied) => seen.copied.push(copied),
        _ => {}
      }
    }
    rect
  };
  let mut rect = Rect::NOTHING;
  for _ in 0..3 {
    rect = show(Vec::new(), &mut seen);
  }
  let mut points = Vec::new();
  let mut y = rect.top() + 2.0;
  while y < rect.bottom() {
    let mut x = rect.left() + 3.0;
    while x < rect.right() {
      points.push(pos2(x, y));
      x += 15.0;
    }
    y += 5.0;
  }
  for (i, &pos) in points.iter().enumerate() {
    show(vec![Event::PointerMoved(pos)], &mut seen);
    if i % 2 == 1 {
      continue;
    }
    for (button, modifiers) in CLICKS {
      let event = |pressed| Event::PointerButton { pos, button, pressed, modifiers };
      show(vec![event(true)], &mut seen);
      show(vec![event(false)], &mut seen);
    }
  }
  let (from, to) = (rect.left_top() + vec2(1.0, 1.0), rect.right_bottom() - vec2(1.0, 1.0));
  let press =
    |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
  show(vec![Event::PointerMoved(from), press(from, true)], &mut seen);
  show(vec![Event::PointerMoved(to)], &mut seen);
  show(vec![press(to, false)], &mut seen);
  show(vec![Event::Copy], &mut seen);
  seen
}

/// An image with no alt text in a link, that the label does not load, shows the href of the link as its text, as
/// a link to that href. Its URL reaches no method of the handler but `load_image`, as text or as href, also when
/// the handler shows the link as a widget. The label does not paint the URL, a screen reader does not read it, and
/// a copy of the text does not hold it.
#[cfg(feature = "images")]
#[test]
fn an_image_in_a_link_with_no_alt_text_does_not_show_its_url() {
  let linked = format!("[![]({REMOTE})]({SITE})");
  let mut wrong = Vec::new();
  for answer in [ImageLoad::Link, ImageLoad::Text] {
    for text in [linked.clone(), format!("Before {linked} after."), cell(&linked), cell(&format!("a {linked} b"))] {
      for widget in [Widget::None, Widget::Inline, Widget::Block] {
        for interactable in [true, false] {
          let handler = TextRecording::new(answer, widget);
          let seen = exercise(&text, &handler, interactable);
          let case = format!("{answer:?}, {text:?}, {widget:?}, interactable {interactable}");
          let calls = handler.calls.borrow();
          if let Some(call) = calls.iter().find(|call| call.contains(REMOTE)) {
            wrong.push(format!("{case}: {call}"));
          }
          if let Some(painted) = seen.painted.iter().find(|painted| painted.contains(REMOTE)) {
            wrong.push(format!("{case}: painted {painted:?}"));
          }
          if seen.access.contains(REMOTE) {
            wrong.push(format!("{case}: in the accessibility tree"));
          }
          if let Some(copied) = seen.copied.iter().find(|copied| copied.contains(REMOTE)) {
            wrong.push(format!("{case}: copied {copied:?}"));
          }
          if let Some(opened) = seen.opened.iter().find(|opened| opened.as_str() != SITE) {
            wrong.push(format!("{case}: opened {opened:?}"));
          }
          if matches!(widget, Widget::None) {
            if !seen.painted.iter().any(|painted| painted.contains(SITE)) {
              let mut painted = seen.painted.clone();
              painted.sort_unstable();
              painted.dedup();
              wrong.push(format!("{case}: the href is not painted: {painted:?}"));
            }
            let mut clicks: Vec<_> = calls.iter().filter(|call| call.starts_with("click(")).collect();
            clicks.dedup();
            if interactable && clicks != [&format!("click({SITE:?}, {SITE:?})")] {
              wrong.push(format!("{case}: clicks {clicks:?}"));
            }
          }
          if !handler.asked.borrow().contains(&REMOTE.to_owned()) {
            wrong.push(format!("{case}: load_image never saw the URL"));
          }
        }
      }
    }
  }
  assert!(wrong.is_empty(), "{wrong:#?}");
}

use std::cell::Cell;

use egui::{pos2, vec2, Context, Event, Id, Pos2, RawInput, Rect, Ui, UiBuilder};
use egui_markdown::MarkdownLabel;

const TEXT: &str = "Before the code.\n\n```\nlet x = 1;\n```\n\nAfter the code.";

/// Over the middle of the three blocks: the code block.
const ON_CODE: Pos2 = pos2(40.0, 50.0);

/// Over the text before the code block.
const OFF_CODE: Pos2 = pos2(2.0, 2.0);

/// How many code blocks the label asks for buttons, and the opacity of their `Ui`, after a few frames with the
/// pointer at `pointer`.
fn buttons(scroll: bool, on_hover: bool, pointer: Option<Pos2>) -> (usize, f32) {
  let ctx = Context::default();
  let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 300.0));
  let calls = Cell::new(0);
  let opacity = Cell::new(f32::NAN);
  let button_fn = |ui: &mut Ui, _: &str, _: &str| {
    calls.set(calls.get() + 1);
    opacity.set(ui.opacity());
  };
  let run = |events: Vec<Event>| {
    calls.set(0);
    let mut output = ctx.run_ui(RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
      let mut child = ui.new_child(UiBuilder::new().max_rect(screen));
      MarkdownLabel::new(Id::NULL.with("buttons"), TEXT)
        .scroll_code_blocks(scroll)
        .code_block_buttons(&button_fn)
        .code_block_buttons_on_hover(on_hover)
        .show(&mut child);
    });
    output.textures_delta.clear();
  };
  run(pointer.map(Event::PointerMoved).into_iter().collect());
  // Let the fade finish.
  for _ in 0..30 {
    run(Vec::new());
  }
  (calls.get(), opacity.get())
}

#[test]
fn buttons_are_opaque_by_default() {
  for scroll in [false, true] {
    assert_eq!(buttons(scroll, false, None), (1, 1.0), "scroll: {scroll}");
    assert_eq!(buttons(scroll, false, Some(OFF_CODE)), (1, 1.0), "scroll: {scroll}");
  }
}

/// The buttons stay in the `Ui` while hidden, so that a touch, the keyboard and a screen reader can reach them.
#[test]
fn buttons_on_hover_fade_in_only_while_the_pointer_is_over_the_code_block() {
  for scroll in [false, true] {
    assert_eq!(buttons(scroll, true, None), (1, 0.0), "scroll: {scroll}");
    assert_eq!(buttons(scroll, true, Some(OFF_CODE)), (1, 0.0), "scroll: {scroll}");
    assert_eq!(buttons(scroll, true, Some(ON_CODE)), (1, 1.0), "scroll: {scroll}");
  }
}

/// The buttons get the language of the code block, the first word of its info string, and not the attributes after
/// it.
#[test]
fn buttons_get_the_first_word_of_the_info_string_as_the_language() {
  let ctx = Context::default();
  let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 300.0));
  for scroll in [false, true] {
    let languages = std::cell::RefCell::new(Vec::new());
    let button_fn = |_: &mut Ui, _: &str, language: &str| languages.borrow_mut().push(language.to_owned());
    let text = "```rust ignore\nlet x = 1;\n```\n\n```rust,no_run\nlet y = 2;\n```\n\n```\nz\n```";
    let mut output = ctx.run_ui(RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
      let mut child = ui.new_child(UiBuilder::new().max_rect(screen));
      MarkdownLabel::new(Id::NULL.with(("languages", scroll)), text)
        .scroll_code_blocks(scroll)
        .code_block_buttons(&button_fn)
        .show(&mut child);
    });
    output.textures_delta.clear();
    assert_eq!(*languages.borrow(), ["rust", "rust", ""], "scroll: {scroll}");
  }
}

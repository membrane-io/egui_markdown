use std::cell::Cell;

use egui::{pos2, vec2, Context, Event, Id, RawInput, Rect, Ui, UiBuilder};
use egui_markdown::MarkdownLabel;

const TEXT: &str = "Before the code.\n\n```\nlet x = 1;\n```\n\nAfter the code.";

/// How many code blocks the label asks for buttons, with the pointer at `pointer` (in a 400x300 screen).
fn button_calls(scroll: bool, on_hover: bool, pointer: Option<egui::Pos2>) -> usize {
  let ctx = Context::default();
  let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 300.0));
  let calls = Cell::new(0);
  let buttons = |_: &mut Ui, _: &str, _: &str| calls.set(calls.get() + 1);
  let run = |events: Vec<Event>| {
    calls.set(0);
    let mut output = ctx.run_ui(RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
      let mut child = ui.new_child(UiBuilder::new().max_rect(screen));
      MarkdownLabel::new(Id::NULL.with("buttons"), TEXT)
        .scroll_code_blocks(scroll)
        .code_block_buttons(&buttons)
        .code_block_buttons_on_hover(on_hover)
        .show(&mut child);
    });
    output.textures_delta.clear();
  };
  run(Vec::new());
  run(pointer.map(Event::PointerMoved).into_iter().collect());
  calls.get()
}

#[test]
fn buttons_show_always_by_default() {
  for scroll in [false, true] {
    assert_eq!(button_calls(scroll, false, None), 1, "scroll: {scroll}");
  }
}

/// The code block is the middle of the three blocks, so the top left corner of the screen is outside it, and
/// its vertical middle is inside it.
#[test]
fn buttons_on_hover_show_only_while_the_pointer_is_over_the_code_block() {
  for scroll in [false, true] {
    assert_eq!(button_calls(scroll, true, None), 0, "scroll: {scroll}");
    assert_eq!(button_calls(scroll, true, Some(pos2(2.0, 2.0))), 0, "scroll: {scroll}");
    assert_eq!(button_calls(scroll, true, Some(pos2(40.0, 50.0))), 1, "scroll: {scroll}");
  }
}

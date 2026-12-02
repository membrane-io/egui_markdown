//! A stream of the document, a few characters at a time, which the controls play, pause, step and scrub.

use eframe::egui;
use egui::Ui;

use super::fade::FADE_CHARS;

/// When the label heals its text.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Heal {
  Off,
  /// While the prefix is shorter than the document, as an app heals a reply until it is complete.
  WhileStreaming,
  Always,
}

pub struct Stream {
  /// The number of characters that show. It has a fraction while the stream plays.
  position: f64,
  playing: bool,
  chars_per_second: f64,
  /// The number of characters that the stream has sent past the end of the document, for the fade. A step or a
  /// scrub sets it to 0, so the fade shows as if the stream had just sent the character.
  ahead: f64,
  pub heal: Heal,
  pub fade: bool,
}

impl Default for Stream {
  fn default() -> Self {
    Self {
      position: f64::INFINITY,
      playing: false,
      chars_per_second: 300.0,
      ahead: f64::INFINITY,
      heal: Heal::WhileStreaming,
      fade: true,
    }
  }
}

impl Stream {
  /// Move the stream on by `dt` seconds, in a text of `len` characters.
  pub fn advance(&mut self, dt: f64, len: usize) {
    let len = len as f64;
    if self.playing {
      if self.position < len {
        self.position = (self.position + dt * self.chars_per_second).min(len);
      } else {
        // The fade goes on after the last character, until that character shows in full.
        self.ahead += dt * self.chars_per_second;
        if self.ahead >= FADE_CHARS as f64 {
          self.playing = false;
        }
      }
    }
    self.position = self.position.min(len);
  }

  /// Whether the stream changes on the next frame, so that the app must repaint.
  pub fn playing(&self) -> bool {
    self.playing
  }

  /// The number of characters that show.
  pub fn chars(&self) -> usize {
    self.position as usize
  }

  /// The byte where the prefix that shows ends in `text`.
  pub fn end(&self, text: &str) -> usize {
    text.char_indices().nth(self.chars()).map_or(text.len(), |(at, _)| at)
  }

  /// Whether the label heals a prefix of `text` that ends at the byte `end`.
  pub fn heals(&self, text: &str, end: usize) -> bool {
    match self.heal {
      Heal::Off => false,
      Heal::WhileStreaming => end < text.len(),
      Heal::Always => true,
    }
  }

  /// The `ahead` argument of the fade, or `None` when no character fades.
  pub fn fade_ahead(&self) -> Option<usize> {
    (self.fade && self.ahead < FADE_CHARS as f64).then_some(self.ahead as usize)
  }

  /// Keep the stream at the end of a text that the user edits, and inside the text otherwise.
  pub fn text_changed(&mut self, old_len: usize, new_len: usize) {
    if self.chars() >= old_len {
      self.position = f64::INFINITY;
      self.ahead = f64::INFINITY;
    }
    self.position = self.position.min(new_len as f64);
  }

  fn jump(&mut self, chars: usize) {
    self.position = chars as f64;
    self.ahead = 0.0;
    self.playing = false;
  }

  pub fn ui(&mut self, ui: &mut Ui, text: &str) {
    let len = text.chars().count();
    ui.horizontal(|ui| {
      if ui.button("Restart").clicked() {
        self.position = 0.0;
        self.ahead = 0.0;
        self.playing = true;
      }
      let play = if self.playing { "Pause" } else { "Play" };
      if ui.button(play).clicked() {
        self.playing = !self.playing;
        if self.playing && self.chars() >= len {
          // Play from the start when the stream is at the end.
          self.position = 0.0;
        }
        self.ahead = 0.0;
      }
      if ui.button("End").clicked() {
        self.position = f64::INFINITY;
        self.ahead = f64::INFINITY;
        self.playing = false;
      }
    });
    ui.horizontal(|ui| {
      let chars = self.chars();
      if ui.button("< word").on_hover_text("Step back one word").clicked() {
        self.jump(word_before(text, chars));
      }
      if ui.button("< char").on_hover_text("Step back one character").clicked() {
        self.jump(chars.saturating_sub(1));
      }
      if ui.button("char >").on_hover_text("Step forward one character").clicked() {
        self.jump((chars + 1).min(len));
      }
      if ui.button("word >").on_hover_text("Step forward one word").clicked() {
        self.jump(word_after(text, chars));
      }
    });
    // The scrubber shows the document cut at a character.
    let mut chars = self.chars().min(len);
    if ui.add(egui::Slider::new(&mut chars, 0..=len).text("chars")).changed() {
      self.jump(chars);
    }
    ui.add(egui::Slider::new(&mut self.chars_per_second, 1.0..=5000.0).logarithmic(true).text("chars per second"));
    ui.horizontal(|ui| {
      ui.label("heal:");
      ui.radio_value(&mut self.heal, Heal::Off, "Off");
      ui.radio_value(&mut self.heal, Heal::WhileStreaming, "While streaming");
      ui.radio_value(&mut self.heal, Heal::Always, "Always");
    });
    ui.checkbox(&mut self.fade, "Fade in the newest words").on_hover_text("The map_job of examples/streaming/fade.rs");
    let end = self.end(text);
    ui.label(format!("Prefix: {} of {len} characters, byte {end} of {}", self.chars(), text.len()));
  }
}

/// The character index after the next word that starts at or after `chars`.
fn word_after(text: &str, chars: usize) -> usize {
  let rest: Vec<char> = text.chars().skip(chars).collect();
  let spaces = rest.iter().take_while(|c| c.is_whitespace()).count();
  let word = rest[spaces..].iter().take_while(|c| !c.is_whitespace()).count();
  chars + spaces + word
}

/// The character index where the word before `chars` starts.
fn word_before(text: &str, chars: usize) -> usize {
  let before: Vec<char> = text.chars().take(chars).collect();
  let spaces = before.iter().rev().take_while(|c| c.is_whitespace()).count();
  let word = before[..before.len() - spaces].iter().rev().take_while(|c| !c.is_whitespace()).count();
  chars - spaces - word
}

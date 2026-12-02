//! The fade of the newest characters. `tests/streaming_fade.rs` includes this file too.

use egui::text::{ByteIndex, LayoutJob, LayoutSection, TextFormat};
use egui::{Color32, Margin};

/// The number of characters that fade in.
pub const FADE_CHARS: usize = 40;

/// Fade in the newest `FADE_CHARS` characters of the job: the newest word is almost transparent.
///
/// `ahead` is the number of characters that the stream has sent past the end of the text: 0 while the text
/// streams, and more after the last character, so that the fade finishes instead of stopping at once.
///
/// The fade changes only colors, so that each glyph stays where the job without the fade puts it:
/// - A section with no text stays: it holds the indent of a list item in its `leading_space`.
/// - A section splits only where a word starts. egui shapes each section on its own, so a split inside a
///   word would drop the kerning between the two characters at the split.
/// - A section with a background, as inline code has, stays whole. Each piece of a split section would take
///   the left and right margin of the background in the layout.
/// - A section with a right-to-left letter, as Hebrew and Arabic have, stays whole. egui guesses the direction of
///   each section from its first letter, so a piece that starts with a right-to-left word would reverse the order
///   of its glyphs.
///
/// A word fades with the alpha of its first character. A section that stays whole, or that has no word start in
/// the fade, as a paragraph of Chinese or a long URL has, fades with the alpha of its start, so it shows in full
/// when it starts before the fade. Inline code fades its text, and not its background.
pub fn fade_in_newest(mut job: LayoutJob, ahead: usize) -> LayoutJob {
  // The index of the next character of the stream, and of the first character that fades.
  let next = job.text.chars().count() + ahead;
  let first = next.saturating_sub(FADE_CHARS);
  let Some((fade_start, _)) = job.text.char_indices().nth(first) else { return job };
  // The alpha of the character at byte `at` grows with the number of characters that came after it.
  let alpha = |at: usize| {
    let index = first + job.text[fade_start..at.max(fade_start)].chars().count();
    (next - index) as f32 / FADE_CHARS as f32
  };
  let mut sections = Vec::new();
  for mut section in std::mem::take(&mut job.sections) {
    let (start, end) = (section.byte_range.start.0, section.byte_range.end.0);
    let text = &job.text[start..end];
    if end <= fade_start || start == end || has_background(&section.format) || text.chars().any(is_right_to_left) {
      if fade_start < end {
        section.format.color = section.format.color.gamma_multiply(alpha(start));
      }
      sections.push(section);
      continue;
    }
    // Give each word of the fade its own section and its own alpha. The part before the fade stays as it is.
    let word_starts = text.char_indices().zip(text.chars().skip(1)).filter_map(|((offset, before), c)| {
      let at = start + offset + before.len_utf8();
      (before.is_whitespace() && !c.is_whitespace() && fade_start <= at).then_some(at)
    });
    let mut cuts: Vec<usize> = std::iter::once(start).chain(word_starts).chain(std::iter::once(end)).collect();
    cuts.dedup();
    for (i, piece) in cuts.windows(2).enumerate() {
      let mut format = section.format.clone();
      format.color = format.color.gamma_multiply(alpha(piece[0]));
      // The leading space goes before the first piece only. Each piece keeps the wrap indent, so that a
      // paragraph that starts inside the section still gets it.
      let leading_space = if i == 0 { section.leading_space } else { 0.0 };
      let byte_range = ByteIndex(piece[0])..ByteIndex(piece[1]);
      sections.push(LayoutSection { leading_space, byte_range, format, ..section.clone() });
    }
  }
  job.sections = sections;
  job
}

/// Whether `format` paints a background, or takes room in the layout for one.
fn has_background(format: &TextFormat) -> bool {
  format.background != Color32::TRANSPARENT
    || !format.background_stroke.is_empty()
    || format.background_margin != Margin::ZERO
}

/// Whether `c` is in a block of right-to-left scripts: the blocks that Unicode gives a right-to-left bidi class by
/// default. They hold each script that egui shapes from right to left, such as Hebrew, Arabic, Syriac and Thaana.
fn is_right_to_left(c: char) -> bool {
  matches!(u32::from(c), 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF)
}

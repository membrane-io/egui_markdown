//! The fade of the newest characters. `tests/streaming_fade.rs` includes this file too.

use egui::text::{ByteIndex, LayoutJob, LayoutSection, TextFormat};
use egui::{Color32, Context, Margin};

/// The number of characters that fade in.
pub const FADE_CHARS: usize = 40;

/// Fade in the last `FADE_CHARS` characters of the job: the newest word is almost transparent.
///
/// The fade changes only colors, so that each glyph stays where the job without the fade puts it:
/// - A section with no text stays: it holds the indent of a list item in its `leading_space`.
/// - A section splits only where a word starts. egui shapes each section on its own, so a split inside a
///   word would drop the kerning between the two characters at the split.
/// - A section with a background, as inline code has, stays whole. Each piece of a split section would take
///   the left and right margin of the background in the layout, and paint its own corners and stroke.
pub fn fade_in_newest(_ctx: &Context, mut job: LayoutJob) -> LayoutJob {
  let len = job.text.len();
  let fade_start = job.text.char_indices().rev().nth(FADE_CHARS).map_or(0, |(i, _)| i);
  let alpha = |at: usize| 1.0 - at.saturating_sub(fade_start) as f32 / (len - fade_start) as f32;
  let mut sections = Vec::new();
  for mut section in std::mem::take(&mut job.sections) {
    let (start, end) = (section.byte_range.start.0, section.byte_range.end.0);
    if end <= fade_start || start == end || has_background(&section.format) {
      if fade_start < end {
        section.format.color = section.format.color.gamma_multiply(alpha(start));
      }
      sections.push(section);
      continue;
    }
    // Give each word of the fade its own section and its own alpha. The part before the fade stays as it is.
    let text = &job.text[start..end];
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

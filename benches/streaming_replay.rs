//! The time of each frame while a reply streams into a label, as a language model sends it.
//!
//! Each scenario is a fixed document. The replay adds 16 bytes to the text on each frame, in a scroll area that
//! follows the bottom, and then shows the whole text for 30 more frames. Nothing depends on the clock, so each run
//! of a scenario shows the same frames. The replay prints, for each scenario, the median, the p95, the p99 and the
//! maximum time of a streamed frame, the median of the first and of the last tenth of the stream, and the median of
//! the frames after the last byte, where the text does not change. A frame that costs more as the reply grows shows
//! as a last tenth that is much larger than the first tenth.
//!
//! ```sh
//! cargo bench --bench streaming_replay                        # every scenario
//! cargo bench --bench streaming_replay -- prose100k code      # the named scenarios
//! cargo bench --bench streaming_replay --features profiling   # and the cache counters
//! ```
//!
//! The time is the CPU time of `Context::run_ui` and `Context::tessellate`. It does not include the GPU.

use std::fmt::Write as _;
use std::time::Instant;

use egui::{vec2, Context, Id, RawInput, Rect};
use egui_markdown::MarkdownLabel;

/// The bytes that each frame adds.
const CHUNK: usize = 16;
/// The frames after the last byte.
const SETTLE_FRAMES: usize = 30;

const SCENARIOS: &[&str] =
  &["prose1k", "prose10k", "prose100k", "code", "table", "lists", "images", "unclosed", "mixed10k", "mixed100k"];

const WORDS: &[&str] = &[
  "the",
  "label",
  "streams",
  "a",
  "reply",
  "while",
  "each",
  "frame",
  "adds",
  "few",
  "bytes",
  "to",
  "end",
  "of",
  "text",
  "layout",
  "cache",
  "keeps",
  "blocks",
  "above",
  "insertion",
  "point",
  "where",
  "they",
  "were",
  "and",
  "measure",
  "height",
  "width",
  "galley",
  "parse",
  "token",
  "model",
  "answer",
  "question",
  "markdown",
  "renders",
  "quickly",
];

/// A generator of words that gives the same words on each run.
struct Words(u64);

impl Words {
  fn next(&mut self) -> u64 {
    self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    self.0 >> 33
  }

  fn word(&mut self) -> &'static str {
    WORDS[self.next() as usize % WORDS.len()]
  }

  fn words(&mut self, n: usize) -> String {
    (0..n).map(|_| self.word()).collect::<Vec<_>>().join(" ")
  }
}

/// The size in bytes that a name such as `prose100k` gives.
fn size(name: &str, prefix: &str) -> usize {
  name[prefix.len()..].trim_end_matches('k').parse::<usize>().expect("a size such as 10k") * 1000
}

/// Add text to `doc` with `add` until `doc` has `target` bytes.
fn fill(doc: &mut String, target: usize, mut add: impl FnMut(&mut String)) {
  while doc.len() < target {
    add(doc);
  }
}

/// The document of the scenario `name`.
fn scenario(name: &str) -> String {
  let mut words = Words(7);
  let mut doc = String::new();
  match name {
    _ if name.starts_with("prose") => fill(&mut doc, size(name, "prose"), |d| {
      let n = 40 + words.next() as usize % 60;
      let (a, b, c, e, f, g) =
        (words.words(n / 2), words.words(2), words.words(n / 3), words.words(2), words.word(), words.words(n / 6));
      let _ = write!(d, "{a} **{b}** {c} *{e}* `{f}` {g}.\n\n");
    }),
    "code" => {
      doc.push_str("Here is the code:\n\n```rust\n");
      let mut i = 0;
      fill(&mut doc, 10_000, |d| {
        let (call, args) = (words.word(), words.words(3));
        let _ = writeln!(d, "    let step_{i} = {call}(\"{args}\")?;");
        i += 1;
      });
      doc.push_str("```\n\nThat is all.\n");
    }
    "table" => {
      doc.push_str("Results:\n\n|");
      for c in 0..12 {
        let _ = write!(doc, " column {c} |");
      }
      doc.push_str("\n|");
      doc.push_str(&"---|".repeat(12));
      doc.push('\n');
      fill(&mut doc, 10_000, |d| {
        d.push('|');
        for _ in 0..12 {
          let _ = write!(d, " {} |", words.words(2));
        }
        d.push('\n');
      });
      doc.push_str("\nDone.\n");
    }
    "lists" => fill(&mut doc, 10_000, |d| {
      let w: Vec<String> = [8, 6, 5, 9, 4, 7, 7].iter().map(|&n| words.words(n)).collect();
      let _ = write!(
        d,
        "- {}\n  - {}\n    - {}\n    - {}\n  - {}\n1. {}\n   1. {}\n\n",
        w[0], w[1], w[2], w[3], w[4], w[5], w[6]
      );
    }),
    "images" => fill(&mut doc, 10_000, |d| {
      let i = words.next() % 1000;
      let text = words.words(30);
      let _ = write!(d, "{text}.\n\n![figure {i}](https://example.invalid/figure_{i}.png)\n\n");
    }),
    "unclosed" => fill(&mut doc, 10_000, |d| {
      // Constructs that stay open for many frames: long emphasis, a long link, inline code, a fence and a table.
      let w: Vec<String> = [10, 25, 12, 6, 8, 10, 10, 5, 5].iter().map(|&n| words.words(n)).collect();
      let path = w[3].replace(' ', "/");
      let _ = write!(
        d,
        "{} **{}** and [{}](https://example.com/{path}) with `{}`.\n\n```\n{}\n{}\n```\n\n| a | b |\n|---|---|\n| {} | {} |\n\n",
        w[0], w[1], w[2], w[4], w[5], w[6], w[7], w[8]
      );
    }),
    _ if name.starts_with("mixed") => {
      let target = size(name, "mixed");
      fill(&mut doc, target, |d| {
        d.push_str(include_str!("../examples/markdown/streaming.md"));
        d.push_str("\n\n");
      });
      let end = (0..=target).rev().find(|&i| doc.is_char_boundary(i)).unwrap_or(0);
      doc.truncate(end);
    }
    _ => panic!("no scenario {name}; the scenarios are {SCENARIOS:?}"),
  }
  doc
}

/// The value at `p` (0 to 1) of the sorted `values`.
fn percentile(sorted: &[f64], p: f64) -> f64 {
  sorted.get(((sorted.len().max(1) - 1) as f64 * p).round() as usize).copied().unwrap_or(f64::NAN)
}

fn sorted(values: &[f64]) -> Vec<f64> {
  let mut values = values.to_vec();
  values.sort_by(f64::total_cmp);
  values
}

/// Replay the scenario `name` and print one row of the table.
fn replay(name: &str) {
  let doc = scenario(name);
  let mut ends = Vec::new();
  let mut end = 0;
  while end < doc.len() {
    end = (end + CHUNK).min(doc.len());
    while !doc.is_char_boundary(end) {
      end += 1;
    }
    ends.push(end);
  }
  let streamed = ends.len();
  ends.extend(std::iter::repeat_n(doc.len(), SETTLE_FRAMES));

  #[cfg(feature = "profiling")]
  let _ = egui_markdown::probe::take_counters().count();

  let ctx = Context::default();
  let mut frame_ms = Vec::with_capacity(ends.len());
  for (frame, &end) in ends.iter().enumerate() {
    let text = &doc[..end];
    let input = RawInput {
      screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(700.0, 800.0))),
      time: Some(frame as f64 / 60.0),
      predicted_dt: 1.0 / 60.0,
      ..Default::default()
    };
    let started = Instant::now();
    let output = ctx.run_ui(input, |ui| {
      egui::CentralPanel::default().show(ui, |ui| {
        egui::ScrollArea::vertical().stick_to_bottom(true).show(ui, |ui| {
          MarkdownLabel::new(Id::unique("reply"), text).heal(end < doc.len()).show(ui);
        });
      });
    });
    std::hint::black_box(ctx.tessellate(output.shapes, output.pixels_per_point));
    frame_ms.push(started.elapsed().as_secs_f64() * 1e3);
  }

  let all = sorted(&frame_ms[..streamed]);
  let tenth = (streamed / 10).max(1);
  let first = sorted(&frame_ms[..tenth]);
  let last = sorted(&frame_ms[streamed - tenth..streamed]);
  let idle = sorted(&frame_ms[streamed..]);
  print!(
    "{name:<10} {:>7} {:>6} | {:>7.3} {:>7.3} {:>7.3} {:>7.3} | {:>7.3} {:>7.3} | {:>7.3}",
    doc.len(),
    streamed,
    percentile(&all, 0.5),
    percentile(&all, 0.95),
    percentile(&all, 0.99),
    all.last().copied().unwrap_or(f64::NAN),
    percentile(&first, 0.5),
    percentile(&last, 0.5),
    percentile(&idle, 0.5),
  );
  #[cfg(feature = "profiling")]
  {
    let counters: Vec<String> =
      egui_markdown::probe::take_counters().filter(|&(_, n)| n > 0).map(|(name, n)| format!("{name}={n}")).collect();
    print!(" | {}", counters.join(" "));
  }
  println!();
}

fn main() {
  // `cargo bench` gives `--bench` and the filter. A name selects a scenario.
  let names: Vec<String> = std::env::args().skip(1).filter(|arg| !arg.starts_with("--")).collect();
  let selected: Vec<&str> =
    if names.is_empty() { SCENARIOS.to_vec() } else { names.iter().map(String::as_str).collect() };
  println!(
    "{:<10} {:>7} {:>6} | {:>7} {:>7} {:>7} {:>7} | {:>7} {:>7} | {:>7}  (ms a frame; idle: after the last byte)",
    "scenario", "bytes", "frames", "median", "p95", "p99", "max", "1st 10%", "last 10%", "idle"
  );
  for name in selected {
    replay(name);
  }
}

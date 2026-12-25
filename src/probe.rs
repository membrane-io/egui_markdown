//! Profiling scopes and cache counters, for a tool that measures the label in each frame.
//!
//! With the `profiling` feature, `scope!` opens a [`profiling`](https://docs.rs/profiling) scope. The backend that
//! the app turns on records the scope. `count!` adds one to a counter, and `take_counters` reads the counters.
//! Without the feature, both macros compile to nothing.

#[cfg(feature = "profiling")]
use std::sync::atomic::{AtomicU64, Ordering};

macro_rules! scope {
  ($name:expr) => {
    #[cfg(feature = "profiling")]
    profiling::scope!($name);
  };
}
pub(crate) use scope;

macro_rules! count {
  ($counter:ident) => {
    #[cfg(feature = "profiling")]
    $crate::probe::add($crate::probe::Counter::$counter);
  };
}
pub(crate) use count;

/// A cache event that the label counts.
#[cfg(feature = "profiling")]
#[derive(Clone, Copy, Debug)]
pub enum Counter {
  /// The text, the frame key and the options match the cached parse.
  DocumentHit,
  /// The label parses the text again.
  DocumentMiss,
  /// The label lays out the whole document as one job.
  DocumentLayout,
  /// A range of text outside the view uses its cached size.
  RangeCulled,
  /// A range of text uses its cached layout again.
  RangeHit,
  /// The label lays out a range of text again.
  RangeMiss,
  /// The label hashes the tokens of a range, because the revision does not show that they are unchanged.
  RangeHash,
  /// A block outside the view uses its cached size.
  BlockCulled,
  /// The label renders a block.
  BlockRendered,
  /// The label asks egui to shape a job into a galley.
  GalleyShaped,
}

#[cfg(feature = "profiling")]
const NAMES: [&str; 10] = [
  "document_hit",
  "document_miss",
  "document_layout",
  "range_culled",
  "range_hit",
  "range_miss",
  "range_hash",
  "block_culled",
  "block_rendered",
  "galley_shaped",
];

#[cfg(feature = "profiling")]
static COUNTERS: [AtomicU64; 10] = [const { AtomicU64::new(0) }; 10];

#[cfg(feature = "profiling")]
#[doc(hidden)]
pub fn add(counter: Counter) {
  COUNTERS[counter as usize].fetch_add(1, Ordering::Relaxed);
}

/// Give the name and the count of each counter since the last call, and set each counter to 0. The counters are
/// global, so they count the events of all labels in the process.
#[cfg(feature = "profiling")]
pub fn take_counters() -> impl Iterator<Item = (&'static str, u64)> {
  NAMES.iter().zip(&COUNTERS).map(|(name, count)| (*name, count.swap(0, Ordering::Relaxed)))
}

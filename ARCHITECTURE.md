# Architecture

This file describes how `egui_markdown` renders a document, the caches that make a frame cheap, and the
rules that a change must keep. The rustdoc of the public API describes how to use the crate.

## Pipeline

`MarkdownLabel::show` (`src/label.rs`) does these steps on each frame:

1. **Heal** (`parser::heal`, only with `.heal(true)`). Close the open constructs of incomplete text, such as
   a code fence, emphasis, a link or a table, so that the parse does not read the rest of the text as part
   of them.
2. **Parse** (`parser::parse`). pulldown-cmark events become a flat list of `Token`s (`src/types.rs`).
3. **Choose the path** (`layout::needs_segmentation`). A table, an image, a blockquote, a block widget link
   and a scrolling code block cannot be text in a galley. A document without them takes the whole-document
   path. A document with them takes the segmented path.
4. **Lay out** (`layout::build_layout`). The tokens become one `LayoutJob`, with a map from each section to
   its token, the character spans of code blocks, rules, task list boxes and inline widgets.
5. **Shape and paint** (`MarkdownLabel::render_galley`). egui shapes the job into a galley. The label paints
   the code block backgrounds and the rules, then the galley, then the task list boxes, then the inline
   widgets of the `LinkHandler`. It handles hover, click and text selection on the galley.

A task list item holds a transparent `[x]` or `[ ]` in the middle of a slot that is as wide as the box, so
that the text of a checked item and of an unchecked item starts at the same x. When a placeholder is wider
than the box, as in a monospace font, the placeholder gets a smaller font with the same row height. The
default egui fonts have no checkbox glyph. The label paints the box in the slot with the look of an
`egui::Checkbox` that is not interactive. It finds the slot from the ` ` after the placeholder, because
egui rounds the x of each glyph, and `[x]` and `[ ]` round differently. The label paints the box after the
galley. A text selection paints the placeholder in the selection text color, and the fill of the box covers
it. A copy of the item gives the placeholder, so that the copy keeps the state of each box.

On the segmented path, `render_token_range` walks the tokens. It flushes the text between two blocks as one
galley (`flush_text_range`), and renders each block as a separate egui widget. A blockquote renders its
tokens in a child `Ui`, so a quote can hold blocks too.

`needs_segmentation` reads the tokens only. It must agree with each `segment_breaks.push` in
`build_layout`. `needs_segmentation_matches_build_layout` (`src/layout.rs`) checks this. A `debug_assert!` in
`render` also fails when `needs_segmentation` chooses the whole-document path for a document that has a
segment break.

## Caches

The label keeps its caches in egui temp data. All caches except `FontsEpoch` have ids that the label
derives from the widget id. A streamed text must keep one widget id while it grows. An id that changes with
the text misses all caches on each frame.

| Cache | Id | Key | It skips |
|-------|----|-----|----------|
| `CachedMarkdownLayout` | `id.with("md_cache")` | `hash_text`: the text, the frame key, `max_rows` and `scroll_code_blocks` | The parse, and on the whole-document path the layout. On the segmented path it holds no layout. |
| `CachedFlushRange` | `id.with(("flush", start))` | `hash_flush_context`: the tokens of the range and the frame key | The layout of one range of text on the segmented path. |
| Segment size | `id.with(("flush_sz", start, hugs))`, where `hugs` is whether the text takes the width of its content, as in `calculate_size`, or the available width | The `CachedFlushRange` key, the wrap width and the break flag | Layout and paint of a range outside the view. |
| `BlockSize` | `id.with(("block_sz", index))` | `hash_block` (the token, the style and the font), the frame key and the available width | Render and paint of a table, an image or a scrolling code block outside the view. A block with an image that loads keeps the URLs of its loading images in the entry. The label asks for them on each frame that it culls the block, and lays out the block once one of them has loaded or failed. |
| `StreamingCodeCache` | `id.with(("code_block", index)).with("code_galley")` | The language, the code font size, dark mode, `pixels_per_point`, the code theme and the fonts epoch, and then the source | Syntect highlighting of a scrolling code block. |
| `InlineCodeCache` | `Id::unique("egui_markdown_inline_code")`, one for each context | The language, the code font size, the bold code family, dark mode and the code theme, and then the source | Syntect highlighting of a code block in a galley. It keeps every block of the last two passes that used it, so that a layout that reads more blocks than it keeps does not drop each block just before it reads it, and the last 32 other blocks. The entry of a source that a new source starts with gives the syntect state after its lines, so a block that grows highlights only its new lines. |
| `ShapeCache` | `Id::unique("egui_markdown_shape")`, one for each context | The whole job, compared, not hashed, and the fonts epoch and `pixels_per_point` | The split, the shape and the join of a long job that did not change. It keeps the galley of each part, so that a job that changes after a pause shapes only its changed parts, also after egui dropped the galleys of the parts that no pass used. It keeps the entries of the last two passes. |
| `FontsEpoch` | `Id::unique` of the viewport id | none | Nothing. It holds the fonts epoch of the viewport, which the frame key and the code block keys hold. |

Without the `syntax_highlighting` feature, `CachedCodeBlock` replaces `StreamingCodeCache`, and its key holds
the source too.

The **frame key** (`frame_key`) holds every input of a layout that is not a token: the style, the code font
size, `LinkHandler::id`, the font, the text color, the egui visuals that `build_layout` reads (dark mode, the
hyperlink color, the strong text color, `Visuals::code`), the egui sizes that it reads (`Spacing::icon_width`
and the size of `TextStyle::Body`, for the slot of a task list box, and the y of `Spacing::item_spacing`, for
the blank row next to a code block), the identity of the code theme, and the fonts epoch. It costs the same on
each frame, whatever the length of the document.

**Scrolling code blocks.** The source, the job and the galley of a `StreamingCodeCache` are each in an
`Arc`, so the clone that `get_temp` makes on each frame copies no text. When the identity is the same and the
new source starts with the complete lines of the cached source, the cache keeps the syntect state after the
last complete line. It highlights only the new complete lines and the incomplete last line. So the cost of a
frame of a growing code block follows the length of the last line, not of the block.

**Skipped hashes.** Each `ParseState` has a generation. An incremental parse records the generation it
started from and the number of tokens it kept (`kept_from`). A cache entry records the generation and the
frame key of the frame that last used it. When `Revision::unchanged` holds, the entry is valid without a
hash of its tokens. Otherwise the label hashes the tokens and compares. So a frame with unchanged text hashes
the text once and hashes no segment.

**Fonts epoch.** A cached layout holds widths that depend on the fonts, and a cached galley holds positions
in the font atlas. egui gives no signal when the fonts change, but it clears its galley cache. `fonts_epoch`
lays out a small probe job once per pass, and gives a new epoch when egui returns a new galley.

## Rules

- **The wrap width is not in a layout key.** `build_layout` writes `max_width` and `break_anywhere` into the
  job, and `render_galley` writes the live values over them before egui shapes the job. A layout key with
  the width rebuilds each job on each frame of a resize. The size caches must hold the width, because a size
  depends on it.
- **Each value that `build_layout` reads from `ui` is in the frame key.** A value that is not in it gives a
  stale layout when the value changes. The `a_label_follows_*` tests in `tests/cache.rs` check the font, the
  visuals, the fonts and the code theme, and `a_task_list_follows_the_icon_width_and_the_body_size` and
  `a_code_block_follows_the_item_spacing` check the egui sizes. They cannot check a value that a change adds.
- **`max_rows` is in `hash_text`.** A change of `max_lines` or of `truncate` lays out the document again.
  The segmented path ignores `max_rows`. `a_label_follows_a_change_of_max_lines` checks this.
- **`build_layout` sets `max_rows` to `usize::MAX - 1` when there is no row limit.** A finite row count
  turns off the paragraph split of egui (egui#5411). egui shapes each paragraph without the `\n` that ends it,
  and the format of that `\n` sets the height of its row here, as on the row of a rule or a task list item.
- **`layout::shape` shapes a long job in parts.** For a job of 2 KB or more with no row limit, it splits after a
  `\n` that ends a section, at least each 1 KB, and egui caches each part. A section that starts at a split, such
  as the empty section that indents a list item, goes to the next part. Each part but the last ends with its
  `\n`, and `shape` removes the empty row that egui adds after it. It does not split after a section with a right
  background margin, because egui adds that margin to the row after it. `Galley::concat` joins the parts, and
  `shape` sets back the x of each row, which `concat` rounds, and the rect of the whole job, from the rect of each
  part. `a_job_shaped_in_parts_matches_the_whole_job` checks that the rows, the glyphs and the bounds are the
  rows, the glyphs and the bounds of the whole job, at six scales and four widths. At a fractional scale, the
  bottom of the rect can differ by 1/32 point, because egui rounds it from a row height that the parts hold only
  rounded.
- **`map_job` runs after the caches.** The cached job is the job before the map, so a map can change on
  each frame at no layout cost.
- **`Token` is at most 88 bytes.** A long document has thousands of tokens, so the size of a token sets
  the memory of the parse. `token_enum_size` in `src/types.rs` fails when a new field makes it larger.

## Incremental parse and heal

A **resume point** is a line where a parse can start again with no state from the text before it: a line in
the first column, after a blank line, outside a code fence, that starts neither a list item nor a quote, where
the parse starts a block at the top level. The heal scan picks the lines that can be resume points, so that heal
changes no text before one. The parse keeps those where pulldown-cmark starts a block at the top level: no code
block, HTML block, list, quote or footnote definition is open there. The scan alone cannot decide it, because it
does not know HTML blocks, and it reads a few lines otherwise than pulldown-cmark, such as a lazy line in a list
item. `ParseState` keeps the owned tokens, the last resume point, the index of its first token, and the text up
to the end of its line. When the next text starts with that text, `ParseState::parse` keeps the tokens before
the index and parses only from the resume point, in one parse that also finds the next resume points and the
index of the first token of each. The last two kept tokens seed the parse, because they decide the breaks
before the next block.

Labels tie the text on the two sides of a resume point. A link reference definition (`[a]: url`) makes each
`[a]` into a link, also before the definition, and a footnote definition (`[^1]: note`) makes each `[^1]`
into a footnote. `Labels` holds the labels that the kept text defines, with the target of each, and the labels
that it uses without a definition, each with the target that a later definition gave it at the parse. Labels
match as in pulldown-cmark: without case, and with each run of ASCII whitespace as one space. The parse of the
end notes its definitions and uses: pulldown-cmark gives the link definitions and the footnote definitions, the
uses of link references with a definition, and through its broken-link callback, the uses without one. The
callback also gives such a use the target of a link definition of the kept text, so a link definition at the top
of a reply ties nothing. A use of a footnote without a definition is text, and pulldown-cmark cannot get a
footnote definition from outside the text, so a scan of the text finds each `[^`. The text is parsed whole,
with no parse of the end first, when the end uses a footnote that the kept text defines. It is parsed whole
after the parse of the end when the end gives a label that the kept text defines or uses another target, or
when the reference links of the text expand 100 000 bytes or more, the least expansion limit of
pulldown-cmark, which a parse of the end would count from 0. The new resume point is the last one that no
footnote ties: no footnote definition before it with a use after it.

Heal changes only the text after the last blank line outside a fence. So the text before a resume point
heals to itself, and `ParseState::heal` heals only the end of the text.

Heal holds back a marker at the end of the text until more text shows what it is: a last line of block
markers (`-` can be a list item or a setext underline), a run of inline markers (`**` can heal to the rule
`****`), the URL of an open link, and an incomplete table line.

`an_incremental_parse_matches_a_full_parse_at_every_prefix` (`src/parser.rs`) streams the example documents,
the streaming fixtures and documents of edge cases one character at a time, with heal on and off. It
compares each prefix with a full heal and parse. The showcase is long, so `the_showcase_streams_as_a_full_parse`
streams it only to each newline, bracket, `<` and block or emphasis marker, and only with the `images`
feature, as the other slow showcase tests run.

## Benchmarks

`benches/markdown.rs` holds Criterion benchmarks:

- `parse_100_sections` and `hash_token_slice_100_sections`: the operations that a cache hit costs.
- `render_steady_state` and `render_steady_state_long`: frames with no change. The caches must make these
  cost almost nothing.
- `render_resizing`: a new width on each frame. It guards the rule that the wrap width is not in a layout
  key.
- `render_streaming_long` and `render_streaming_long_healed`: a reply that streams in, with heal off and on.
  They guard the incremental parse and the skipped hashes.
- `render_scroll_code_steady_state` and `render_scroll_code_streaming_append`: a scrolling code block that
  does not change, and one that grows.

`benches/streaming_replay.rs` is not a Criterion benchmark. It replays fixed documents into a label, 16 bytes a
frame, and prints the median, the p95, the p99 and the maximum time of a frame, and the median of the first and
of the last tenth of the stream, for prose of 1, 10 and 100 KB, a large code block, a wide table, nested lists,
images, unclosed markers and mixed documents. A last tenth that is much larger than the first tenth shows a cost
that grows with the document while only its end changes. With `--features profiling`, it also prints the cache
counters of each scenario.

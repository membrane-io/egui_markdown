# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- The `profiling` feature, off by default. It adds [`profiling`](https://docs.rs/profiling) scopes to the heal,
  the parse, the layout, the shape and the paint of a label, and cache counters for a tool that measures the
  label in each frame. ([#69])
- `preload_code_languages`, which prepares the syntect syntax of each language that it gets. syntect prepares a
  syntax the first time that it highlights the language, which takes about 10 ms, so the first code block in a
  language took one long frame. An app can call the function on a thread at its start. ([#69])

### Fixed

- A code block in the galley, as without `scroll_code_blocks`, no longer gets a full syntect highlight on each
  layout. The whole-document path lays out the document again on each frame of a stream, so each frame
  highlighted every code block of the reply. Now a code block that does not change gets no highlight, and a code
  block that grows highlights only its new lines. With the shape in parts below, a 10 KB code block that streams
  in costs 0.5 ms a frame, not 17.4 ms. ([#69])
- A long document on the whole-document path, such as a reply of prose, lists and code blocks, no longer gets
  shaped whole on each frame that it changes. The label shapes it in parts of about 1 KB that egui caches, and it
  splits only after a `\n` that ends a section, so the rows are the rows of the whole document. A reply that grows
  shapes only its last part again: 100 KB of prose costs 0.3 ms a frame, not 11.5 ms. A long label that does not
  change gets the galley of the last frame, so it costs less than before too. ([#69])

## [0.2.1] - 2026-12-03

This release fixes the layout of many blocks, and in a few places it changes what `parse()` gives and how the
label calls a `LinkHandler`: the tokens of a formatted link, of a code block's info string, and of some lists,
listed under Changed, and the `Ui` of `LinkHandler::paint_inline_widget` and the `valign` of a link from
`LinkHandler::layout_link`, listed under Fixed. An app that only shows a `MarkdownLabel` needs no change, but
its layout changes where a fix applies.

### Added

- `LinkHandler::load_image` and `ImageLoad`, which decide which image URLs a label loads, for example to block
  remote images in the reply of an agent. `ImageLoad::Load`, the default, loads the image. `ImageLoad::Link`
  shows a link to the image instead, as without the `images` feature, and a click on it opens the image.
  `ImageLoad::Text` shows the alt text as plain text, with no link to the image, which suits untrusted text.
  `ImageLoad` is non-exhaustive, so that a later version can add an answer. ([#57])
- The `showcase` example and `examples/markdown/showcase.md`: one document, in numbered sections, with every
  markdown construct that the crate renders, and controls for each option of the label, for the images, the
  style and a stream of the document. `tests/showcase.rs` snapshots each section, and the sections that wrap the
  most at a narrow width. It renders the document as it streams, at the end of each line, and checks that heal
  keeps the code blocks of each prefix that can change them. ([#62])

### Changed

- The docs of `MarkdownLabel::map_job` say how a map that splits sections keeps the layout: it keeps the empty
  sections that indent list items, keeps in one piece a section with a background, with right-to-left text, or
  where a split changes the script that egui guesses for a piece, and splits only where a word starts. ([#58])
- The fade of the `streaming` example no longer moves the text, a fix to the example and not to the crate. A
  list item showed at the left edge, and inline code was wider, until the text left the fade. The example fades
  in words instead of characters, so that it keeps the kerning, and the fade finishes after the last character
  instead of stopping at once. ([#58])
- An image without a size no longer stretches to fill the available width. It shows at its natural size, as in a
  browser, and shrinks only to the available width. ([#59])
- `parse()` gives a `Token::Link` for each run of the text of a link with one style, so `[**bold** text](url)`
  gives a token for `bold` and one for ` text`, each with its own `TokenStyle`, where it gave one token with the
  text `bold text` and the style around the link. Outside a table, two links next to each other have an empty
  `Token::Text` between them, so that the tokens of one link are the link tokens next to each other. The
  `LinkHandler` still sees each link once, with its whole text, and with the font of the text around the link,
  in bold when bold covers all its text and the app registers a bold font. Inline code and strikethrough in the
  link do not reach the handler. ([#67])
- A streamed reply with a footnote, a link reference definition, or a line that starts with `<` no longer makes
  each later frame parse the whole text. The incremental parse now starts again after an HTML block once the
  block ends, after a link reference definition, and after a footnote definition once no later text uses its
  label. On a reply of 16 KB with a footnote near its start, a frame took 80 µs on average to heal and parse,
  and 150 µs near the end, and now takes 3 to 4 µs, as without the footnote. ([#66])
- `Token::CodeBlock::language` is the first word of the info string of the fence, up to ASCII whitespace or a
  comma, as on GitHub and in rustdoc, and no longer the whole info string, so `parse` no longer gives the words
  after the language. A fence such as `` ```rust ignore `` or `` ```rust,ignore `` had no syntax colors, and
  `MarkdownLabel::code_block_buttons` got `rust ignore` as its language. ([#66])
- `parse()` gives other tokens for some lists and blocks: the `ListMarker` of an ordered list with `)`
  delimiters ends with `)`, a loose list, an HTML block and each paragraph of a footnote after the first have a
  `Newline` before them, and a quote in a list item has other `ListMarker` and `Newline` tokens around its
  `BlockquoteStart`. ([#67])

### Fixed

- An empty fenced code block showed nothing, and a fenced block with only blank lines showed a thin strip. A
  streamed fence showed nothing until its first code character. Now an empty code block is an empty box with the
  height of a block with one line, as on GitHub, from the moment its fence opens. Heal closes a streamed fence
  in a list item with a closing fence in the item, so the fence shows one box. ([#56])
- Heal did not find a fence that starts on the line of a list marker, as in `` - ```bash ``, and added a
  backtick to its code while it streamed. ([#56])
- A code block has the same space above and below it with `scroll_code_blocks` on and off: the space that the
  label puts between two blocks, such as between a paragraph and a table. Without `scroll_code_blocks`, two code
  blocks next to each other were 5 points apart, and a code block was 11 points from text, where a scrolling
  code block was 12 points from both. A code block without `scroll_code_blocks` now follows
  `MarkdownStyle::block_spacing` and the y of `Spacing::item_spacing`, as a scrolling one does, so with a larger
  `block_spacing` the space grows by more than 1 point: with a `block_spacing` of 40, a code block is 44 points
  from text, where it was 11. ([#61])
- A link from `LinkHandler::layout_link` with no `line_height` had the row height of its font, so a row that
  held only that link was shorter than a row of text. It now gets the row height of the text around it. In the
  middle of a paragraph, that link now sits on the baseline of the text around it, where it was 1 point lower.
  egui centers the link in that row height, so its `valign` no longer applies when its `line_height` is `None`.
  ([#60])
- An image without a size shrank to the height of the view in a scroll area, so its size depended on where it
  was. The height of the view no longer bounds it. ([#59])
- From the second frame on, `calculate_size` measured an image or a table narrower than the available width, and
  the text of a label that does not hug its content, as wide as the available width, so a button or a chip sized
  from it was too wide. In a label that hugs its content, an image or a table outside the view also took the
  available width. Now each takes the width that it shows at. ([#59])
- On a wrapped row in a list item or a quote, the hover underline, the hover and click area of a link, inline
  widgets and task boxes were placed by the width of the row's indent to the left of their text. A click in the
  indent of a wrapped row, or on text just before a link on it, opened the link, and a click on the end of the
  link did nothing. They now line up with their text. A pointer between two letters of a link no longer falls
  through it. ([#63])
- An image without a size that was outside the view when it finished loading, in a block or in a table cell,
  kept the height of its loading square until it scrolled into the view, as in a streamed reply that the user
  scrolled up from. The label and the scroll bar were too short, and jumped when the image came into the view,
  and `calculate_size` measured the same wrong height. Now the image takes its size when it loads, also outside
  the view. ([#64])
- A paragraph with an inline widget, such as a status badge, had the item spacing of its parent `Ui` after it
  for each widget, but only while it was in the view. Outside the view it kept the height of its text, so from
  the second frame a label that culled was shorter than one that culled nothing, by 12 points for the showcase,
  and `calculate_size` then measured the shorter height. The label now paints an inline widget in a child `Ui`
  that allocates no space, so the paragraph has the height of its text, in and out of the view. A
  `LinkHandler::paint_inline_widget` that allocates space in its `Ui` no longer makes the label taller. ([#65])
- An image that failed to load, which shows its alt text, took the available height of egui's default fit, so
  below the view in a scroll area it was 0 high, and its height depended on where it was. It now has the size of
  its alt text in and out of the view, as a loaded image has its own size. ([#65])
- An HTML block, which shows as written, had no space above it, and its first line joined the row of the
  paragraph before it. Now it is a block of its own, with the space of a paragraph above and below it, as on
  GitHub. ([#67])
- The paragraphs of a footnote ran together on one row. Now each one starts a row, with the space between two
  paragraphs above it. ([#67])
- The rows that a task list item wraps onto started under its box, not under its text. ([#67])
- A quote in a list item had its bar at the left edge of the list, and its text and its code blocks at the x of
  the item text past the bar. Now the quote starts at the x of the item text, as on GitHub, and a list or a code
  block in it lays out from the edge of the quote. ([#67])
- A quote or a code block on the line of a list marker, as in `- > quote` or `` - ```bash ``, put the bullet on
  a row of its own above the block. Now the bullet is on the row of the first line of the block, left of the
  block, as on GitHub. ([#67])
- An ordered list with `)` delimiters, as in `1)`, showed `1.`. Now its markers keep the delimiter of the
  source. ([#67])
- A loose list, with a blank line between its items, showed its items as close as the items of a tight list. Now
  each item of a loose list has the space between two paragraphs above it, as on GitHub. ([#67])
- The formatting in the text of a link, as in ``[**bold** and `code`](url)``, was lost, and the link showed as
  plain link text. Now each formatted run of the link keeps its style, as on GitHub: italic, strikethrough,
  inline code, and bold where the app registers a bold font. A hover on any run underlines the whole link, and a
  click on any run opens it, with the text of the whole link. A link that the `LinkHandler` takes over, as a
  widget or with `layout_link`, reaches the handler once with its whole text, and shows without formatting. A
  link in a table cell still shows no formatting. ([#67])
- Heal did not find a fence in a quote, as in `` > ```rust ``. While the reply streamed, the code block went
  away when its fence arrived, and each line of its code showed a backtick at its end. Heal now follows quotes,
  nested quotes and list items in quotes, and closes the fence with the quote markers of its opening line.
  ([#66])
- Heal took a run of backticks or tildes with a tab or a no-break space after it as the closing fence of a code
  block, where pulldown-cmark takes the run as code. While the code block streamed, heal could add an inline
  closer, such as a backtick, to its code. ([#66])
- The incremental parse of a streamed reply could differ from a full parse of the same text, and the label
  showed a later paragraph as text where it was code, or code where it was text, until the reply changed: after
  a closing fence with a tab or a no-break space after it, after a line that ends with a lone `\r`, and after a
  fence on a list marker that cannot interrupt a paragraph, as in `` Text\n2. ``` ``. The incremental parse now
  starts again only where pulldown-cmark starts a block. ([#66])

## [0.2.0] - 2026-12-01

### Breaking

- The crates need egui 0.38, for `Visuals::code`, `Visuals::table`, `LayoutSection::wrap_indent`, and the
  `background_margin`, `background_corner_radius` and `background_stroke` fields of `TextFormat`. Version 0.1.0
  needed egui 0.33. ([#13], [#20])
- The crates need Rust 1.95. Version 0.1.0 needed Rust 1.80. ([#14])
- `MarkdownLabel::show` returns a `MarkdownLabelOutput`. Its `response` covers the whole label, and
  `link_clicked` is true for a click on a link. A caller that used `show` as the last expression of a
  closure that returns `()` must add a `;`. ([#11], [#32])
- `MarkdownStyle::code_font_size` is an `Option<f32>`. `None`, the default, uses the size of
  `TextStyle::Monospace` in the egui style, as `ui.code()` does. Version 0.1.0 used a fixed `10.0`.
  ([#30])
- `CodeBlockStyle::corner_radius` is removed. A code block takes its corner radius from
  `egui::Visuals::code`. ([#20])
- `LinkHandler::layout_link` receives the `&Ui`.
- `LinkHandler::paint_inline_widget` runs once for each link, not once for each row. It receives the
  font of the link and an `InlineWidgetRow` for each row. ([#16])
- `Token::Link` has a `style: TokenStyle` field, and `Token::Image` has `width`, `height` and `link`
  fields. `link` holds the `ImageLink` around the image, with its `href` and `title`. A pattern that names
  every field must add them or `..`, and a struct literal must add them. ([#14], [#18], [#50])
- `MarkdownStyle` has the new fields `list` and `line_height_ratio`, and `HorizontalRuleStyle`
  has the new field `height`. A struct literal that names every field must add them or
  `..Default::default()`. ([#2], [#3], [#10], [#34])
- The modules `label`, `layout`, `link`, `paint`, `parser`, `style`, `table`, `theme` and `types` are
  private. Import the public types from the crate root, for example `egui_markdown::InlineCodeStyle` in
  place of `egui_markdown::style::InlineCodeStyle`. ([#37])
- The layout, paint and table functions of those modules are not public, for example `build_layout`,
  `highlight_code`, `compute_code_block_rects` and `render_table`. ([#37])
- `cursor_from_pos`, `glyph_at_index`, `last_non_whitespace_glyph` and `CodeThemeArg` are not public.
  ([#37])
- `default_code_theme` is removed. Call `egui_extras::syntax_highlighting::CodeTheme::from_style`.
  ([#37])
- `MarkdownStyle::ui` does not show the Dark and Light buttons. They changed the visuals of the whole
  app. The `style` example shows them. ([#37])

### Added

- `MarkdownLabel::code_block_buttons_on_hover`, which fades in the buttons of a code block while the pointer is
  over the code block, so that they do not cover the code the rest of the time. ([#53])
- An image has its alt text. A screen reader reads it, and an image that fails to load shows it next to the
  warning sign.
- Without the `syntax_highlighting` feature, code blocks use the built-in highlighter of `egui_extras`
  instead of one plain color.
- The `egui_markdown_style` crate, which holds `MarkdownStyle` and the other style types. An
  application can store a style without a dependency on the renderer. ([#2])
- `set_style` and `global_style`, which install and read one `MarkdownStyle` for an `egui::Context`.
- `set_code_themes` and `code_theme`, which install and read a dark and a light syntect theme for an
  `egui::Context`.
- `MarkdownStyle::line_height_ratio`, the height of a row of body text divided by the font size.
  ([#34])
- `ListStyle`: a list marker is right-aligned in a slot, so all items of a level start their text at
  the same x. ([#3])
- Tables take their look from `egui::Visuals::table`: the cell margins, the stripes, the fills, the lines,
  the outline and its corner radius. A table that does not fit shows the outline on the cut edge and an
  inner shadow. ([#10], [#51])
- `MarkdownLabel::wrap_mode`, `wrap`, `truncate` and `extend`, as on `egui::Label`, and
  `MarkdownLabel::overflow_wrap` with `OverflowWrap`. `.truncate().max_lines(3)` elides after three
  rows. ([#6])
- `MarkdownLabel::hug_content`, which makes the label as wide as its content. ([#9])
- `MarkdownLabel::shrink_code_blocks` and `code_block_min_width`, which size a scrolling code block to
  its content. ([#1])
- `MarkdownLabel::map_job`, which changes the layout job before the label shapes it, for example to
  fade in new text. ([#8])
- `LinkHandler::hover_text`, a tooltip for a link. A link with a title, such as `[text](url "Docs")`,
  shows the title when the handler gives no text. ([#11], [#14])
- The `extra_syntaxes` feature: TypeScript, TSX, JSX and the other syntaxes of `bat`, through
  `two-face`. ([#15])
- A code block shows the italic, bold and underline that the syntect theme gives a scope. Bold code
  uses a registered `"mono-bold"` font family. ([#15])
- The HTML tags `<img>`, with `width` and `height`, and `<br>`, also in a table cell. ([#18])
- `LinkStyle` derives `Clone`, `Copy`, `Debug`, `PartialEq` and `Eq`.

### Changed

- The row height follows the font size. A row of body text is `line_height_ratio` times the font size,
  and a heading or inline code row is at least as tall as its font. Headings at the default size get
  taller rows, so a label with a heading is taller than before. ([#34])
- Inline code uses the monospace font, at the size of the text around it. Bold inline code uses the
  `"mono-bold"` family when the app registers one. ([#30])
- A wrapped row of a list item or of a code line starts at the indent of the line. ([#3], [#20])
- A nested list starts its marker at the x of the text of its parent item.
- A horizontal rule has one blank row above it and one below it, and its row is
  `HorizontalRuleStyle::height` tall.
- Inline code takes its margin, corner radius and border from `egui::Visuals::code`. With the default
  egui visuals, inline code has rounded corners and 2 points of space on each side, and no border.
  ([#10], [#20])
- A shift-click extends the text selection, as on `egui::Label`. Shift no longer turns off selection.
  An app that uses Shift for something else can pass `.selectable(!ui.input(|i| i.modifiers.shift))`.
  ([#14])
- `heal()` holds back a marker at the end of the text, such as `-`, `1.` or `**`, and the URL of an
  open link, until more text shows what it is. A click on a link with an empty href opens nothing.
  ([#12], [#42])
- A link in a table cell uses the `LinkHandler`. Version 0.1.0 opened the URL of the link and did not
  call the handler.
- A link in a table cell has the same hover and click as a link in the text. It shows the tooltip of
  `LinkHandler::hover_text`, else the title, else the href when `url_in_tooltip` is set. A click on a
  link with an empty href in a cell does not call `LinkHandler::click`. ([#42])
- `MarkdownLabel::calculate_size` runs the render of `show` in an invisible child `Ui`, so it counts
  tables, blockquotes, images and scrolling code blocks. `calculate_size` and `layout_in_ui` heal the
  text when `heal` is on.
- The background of a code block starts at the left edge of the label and ends at its right edge. The
  label allocates the padding of a code block at its top and bottom. The code text is 4 points further
  right than before, and the code block buttons use the padding of `CodeBlockStyle`. ([#35])
- A code block in the text galley gets the background fill of `egui::Visuals::code`, as a scrolling
  code block does. ([#10])
- Seven small examples replace the examples `simple` and `advanced`: `hello_world`, `editor`, `streaming`,
  `links`, `code_blocks`, `style` and `images`. Each example shows one topic. ([#39])
- A click on a link opens it in a new tab only with a modifier key or the middle button, as `egui::Hyperlink`
  does. Before, every click asked for a new tab. On the web, a plain click now opens the link in the same tab.
  ([#43])
- Without the `images` feature, an image link in a table cell shows the title of the image as its tooltip.
  ([#47])
- A break or an image in the text of a link, as in `[a<br>b](url)`, splits the link into parts. A click
  reaches `LinkHandler::click` once for each part, with the text of that part, and a link that the
  `LinkHandler` shows as a block widget or an inline widget shows one widget for each part. ([#50])
- A table takes its cell margins, stripes, fills and lines from `egui::Visuals::table`. With the default egui
  visuals, a table is striped, as in version 0.1.0, and each cell has a margin of 4 points on the left and
  right and 2 points at the top and bottom. Version 0.1.0 added 16 points to the width of each column, and
  gave the header a height of 20 points and each row a height of 18. ([#51])

### Fixed

- A code block in a list item covered the item text and the next item. ([#29])
- A table measured smaller in a sizing pass than it shows, so `Harness::fit_contents` or an auto-sized
  `Area` cut off the end of the label. ([#28])
- Without the `syntax_highlighting` feature, a code block was gray and hard to read in light mode.
  ([#23])
- Screen readers did not read the text of the label. The text of a scrolling code block could not be
  selected. ([#24])
- A label kept an old layout after a change of its font, of the egui fonts, of the visuals, of the code
  theme, of `max_lines` or of `scroll_code_blocks`. ([#33])
- `TextWrapMode::Truncate` on the surrounding `Ui` wrapped the text.
- `heal()` errors in streamed text: a `**` at the end showed as a rule, a `-` under a line made a
  heading, a `* item` bullet or `2 * 3` showed a stray `*`, a `~~~` fence closed with backticks, a
  table header showed as raw text and then as a table, and a footnote reference lost its `]`. ([#12],
  [#14])
- The text of a link or an image kept only its last styled run.
- Inline code and links in a heading did not have the size of the heading. Inline code in bold text was
  not bold.
- `LinkStyle::underline` had no effect.
- A blockquote had no block spacing above it. A block widget link had no block spacing, and the text
  after it started with a space. A later paragraph or a code block of a list item started on the row
  of the item text.
- Inline code in a table cell had no space after its background. A cell with a link dropped the inline
  code background, italics and strikethrough of its other text.
- The link underline was at the bottom of the row, not under the text.
- Two tables in one label shared a scroll id. ([#2])
- The scroll bar of a table was outside the border of the table. ([#17])
- A table or an image outside the view kept its height from an old width. ([#18])
- A link in a table cell showed no tooltip, opened an empty URL, and did not set
  `MarkdownLabelOutput::link_clicked`. ([#42])
- A task list item shows a checkbox that the label paints, not a `☐` or `☑` character that the default
  egui fonts do not have. A copy of the item gives `[ ]` or `[x]`, so that the copy keeps the state of the
  box. ([#44])
- Without the `images` feature, an image link in the text showed no tooltip, opened an empty URL, did not
  set `MarkdownLabelOutput::link_clicked`, and used the body font, not the font of the label. ([#47])
- With `url_in_tooltip`, a link with an empty href showed an empty tooltip. ([#47])
- A linked image, such as `[![logo](logo.png)](https://site)`, did not open the link. Without the `images`
  feature, it opened the image and added an empty row. With the feature, a click on the image did nothing, and
  in a table cell only a thin strip opened the link. Now the image is one link to the href of the link, as on
  GitHub, and it uses the `LinkHandler`. The text of a link around an image keeps its order around the image,
  and a link in the alt text of an image gives no link. An `<img>` tag in a link, such as
  `[<img src="logo.png" width="60">](https://site)`, is a linked image too. ([#50])
- A hard line break or a `<br>` in the text of a link came before the text of the link, and in a table cell a
  `<br>` in a link was lost. ([#50])
- An image in the alt text of an image, such as `![a ![b](u1) c](u2)`, showed as the inner image, and the rest
  of the alt text showed as text after it. Now it is one image of `u2` with the alt text `a b c`, as in
  CommonMark. ([#50])
- A label that is not interactable still opened a link in a table cell, and without the `images` feature an
  image link, with the hover and the `LinkHandler` of a link. Now these links have no hover and no click, as a
  link in the text. ([#50])
- An HTML tag other than `<br>` and `<img>` in a link, as in `[a <span>b</span> c](url)`, showed as text in
  front of the link. Now it is text of the link, in its place. ([#50])
- `heal()` closed only the outer `[` of a link or an image in a link. A streamed linked image showed a `[` and
  the `](` of the link as text until the link was complete. Now each open image gets its `]()`, and so does the
  innermost open link, so the image is a linked image from the first character of its alt text. A `[` before a
  link that formed, or in an earlier list item, heading or quote paragraph, stays text and gets no closer.
  ([#50])
- A table with no body rows, as a streamed table is before its first row, showed the header line at its bottom
  edge, and the square corners of the header fill and of the line showed outside a rounded outline.
  ([#52])
- In a centered layout, such as `ui.vertical_centered`, the outline of a table reached the center of the layout,
  past the last column. ([#52])

### Performance

- The label parses and heals a streamed text only from the last point where the parse can start
  again. ([#14])
- A frame with unchanged text hashes no text segment, and a block outside the view stays culled while
  text streams in elsewhere. ([#14])
- The segmented render path copies no tokens on a cached frame. ([#14])
- A scrolling code block highlights only the new lines when the code grows.

## [0.1.0] - 2026-03-23

### Added

- CommonMark markdown parser via `pulldown-cmark` with extensions: tables, strikethrough, footnotes, task lists.
- `MarkdownLabel` widget with text selection, clickable links, and cached layout.
- Syntax-highlighted code blocks via `syntect` (feature: `syntax_highlighting`).
- Custom syntax theme support via `MarkdownLabel::code_theme()` - pass your own `syntect::highlighting::Theme` instead of the built-in default.
- Scrollable code blocks with horizontal scroll and copy button overlay.
- Code block background fill using `ui.visuals().code_bg_color`.
- Image rendering via `egui_extras` (feature: `images`, `svg`).
- Table rendering with column alignment and pre-measured column widths.
- `heal_table()`, which completes a partial table separator in streaming input.
- Blockquote rendering with configurable indent and vertical bar.
- Horizontal rules.
- Nested ordered and unordered lists.
- Task list checkboxes.
- Footnote references and definitions.
- `heal()` function to auto-close unclosed code fences, bold, italic, strikethrough, inline code, and links for streaming input.
- `MarkdownStyle` for customizable visual styling (inline code, code blocks, headings, horizontal rules, blockquotes, block spacing, code font size, default code language).
- `LinkHandler` trait for custom link styling (`link_style`), click handling (`click`), inline layout (`layout_link`), inline widgets (`inline_widget_size` / `paint_inline_widget`), and block-level widgets (`is_block_widget` / `block_widget`).
- `LinkHandler::id()` for cache invalidation when handler behavior changes.
- Differentiated heading sizes: H1=1.6x, H2=1.35x, H3=1.2x, H4=1.1x, H5=1.05x, H6=1.0x.
- `section_for_char()` on-demand lookup (replaces per-frame allocation).
- Language alias mapping (`ts`/`tsx`/`jsx` to `javascript`) for broader syntax highlighting coverage.
- `render_galley` wrap-width fix - text re-wraps correctly when the container resizes.
- Two examples: `simple` (editor + rendered output), `advanced` (style editor, custom link handlers, inline widgets, streaming simulation).

[Unreleased]: https://github.com/membrane-io/egui_markdown/commits/main
[0.2.1]: https://crates.io/crates/egui_markdown/0.2.1
[0.2.0]: https://crates.io/crates/egui_markdown/0.2.0
[0.1.0]: https://crates.io/crates/egui_markdown/0.1.0
[#1]: https://github.com/membrane-io/egui_markdown/pull/1
[#2]: https://github.com/membrane-io/egui_markdown/pull/2
[#3]: https://github.com/membrane-io/egui_markdown/pull/3
[#6]: https://github.com/membrane-io/egui_markdown/pull/6
[#8]: https://github.com/membrane-io/egui_markdown/pull/8
[#9]: https://github.com/membrane-io/egui_markdown/pull/9
[#10]: https://github.com/membrane-io/egui_markdown/pull/10
[#11]: https://github.com/membrane-io/egui_markdown/pull/11
[#12]: https://github.com/membrane-io/egui_markdown/pull/12
[#13]: https://github.com/membrane-io/egui_markdown/pull/13
[#14]: https://github.com/membrane-io/egui_markdown/pull/14
[#15]: https://github.com/membrane-io/egui_markdown/pull/15
[#16]: https://github.com/membrane-io/egui_markdown/pull/16
[#17]: https://github.com/membrane-io/egui_markdown/pull/17
[#18]: https://github.com/membrane-io/egui_markdown/pull/18
[#20]: https://github.com/membrane-io/egui_markdown/pull/20
[#23]: https://github.com/membrane-io/egui_markdown/pull/23
[#24]: https://github.com/membrane-io/egui_markdown/pull/24
[#28]: https://github.com/membrane-io/egui_markdown/pull/28
[#29]: https://github.com/membrane-io/egui_markdown/pull/29
[#30]: https://github.com/membrane-io/egui_markdown/pull/30
[#32]: https://github.com/membrane-io/egui_markdown/pull/32
[#33]: https://github.com/membrane-io/egui_markdown/pull/33
[#34]: https://github.com/membrane-io/egui_markdown/pull/34
[#35]: https://github.com/membrane-io/egui_markdown/pull/35
[#37]: https://github.com/membrane-io/egui_markdown/pull/37
[#39]: https://github.com/membrane-io/egui_markdown/pull/39
[#42]: https://github.com/membrane-io/egui_markdown/pull/42
[#43]: https://github.com/membrane-io/egui_markdown/pull/43
[#44]: https://github.com/membrane-io/egui_markdown/pull/44
[#47]: https://github.com/membrane-io/egui_markdown/pull/47
[#50]: https://github.com/membrane-io/egui_markdown/pull/50
[#51]: https://github.com/membrane-io/egui_markdown/pull/51
[#52]: https://github.com/membrane-io/egui_markdown/pull/52
[#53]: https://github.com/membrane-io/egui_markdown/pull/53
[#56]: https://github.com/membrane-io/egui_markdown/pull/56
[#57]: https://github.com/membrane-io/egui_markdown/pull/57
[#58]: https://github.com/membrane-io/egui_markdown/pull/58
[#59]: https://github.com/membrane-io/egui_markdown/pull/59
[#60]: https://github.com/membrane-io/egui_markdown/pull/60
[#61]: https://github.com/membrane-io/egui_markdown/pull/61
[#62]: https://github.com/membrane-io/egui_markdown/pull/62
[#63]: https://github.com/membrane-io/egui_markdown/pull/63
[#64]: https://github.com/membrane-io/egui_markdown/pull/64
[#65]: https://github.com/membrane-io/egui_markdown/pull/65
[#66]: https://github.com/membrane-io/egui_markdown/pull/66
[#67]: https://github.com/membrane-io/egui_markdown/pull/67
[#69]: https://github.com/membrane-io/egui_markdown/pull/69

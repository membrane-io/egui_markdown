//! The CommonMark parser, and [`heal`] for incomplete text.

use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;

use pulldown_cmark::{BrokenLink, CowStr, Event, LinkType, Options, Parser, Tag, TagEnd, TextMergeWithOffset};
use unicase::UniCase;

use crate::types::{Alignment, ImageLink, Markdown, TableData, Token, TokenStyle};

#[derive(Clone)]
struct ListInfo {
  is_ordered: bool,
  number: u64,
  /// The delimiter after the number of an ordered item, `.` or `)`.
  delimiter: char,
}

/// The delimiter of the ordered list marker at the start of `source`, after its indent and the quote markers before
/// it: `)` for `1)`, and else `.`.
fn ordered_delimiter(source: &str) -> char {
  let marker = source.trim_start_matches([' ', '\t', '>']).trim_start_matches(|c: char| c.is_ascii_digit());
  if marker.starts_with(')') {
    ')'
  } else {
    '.'
  }
}

fn trim_end_newlines<'s>(s: CowStr<'s>) -> CowStr<'s> {
  match s {
    CowStr::Borrowed(s) => CowStr::Borrowed(s.trim_end_matches('\n')),
    s if s.ends_with('\n') => CowStr::Boxed(s.trim_end_matches('\n').into()),
    s => s,
  }
}

/// Add `text` to the end of the text in `slot`. A link or image holds one string, and pulldown-cmark
/// gives its text as one event for each styled run, such as `a `, `b` and ` c` for ``[a `b` c](u)``.
fn append_text<'s>(slot: &mut Option<CowStr<'s>>, text: CowStr<'s>) {
  *slot = Some(match slot.take() {
    None => text,
    Some(before) => CowStr::Boxed(format!("{before}{text}").into_boxed_str()),
  });
}

/// A link that the parser is in.
struct OpenLink<'s> {
  href: CowStr<'s>,
  title: Option<CowStr<'s>>,
  /// The style of the text of the link at the position of the parser: the style around the link, and the
  /// emphasis, strong emphasis and strikethrough that are open in the link. Each [`Token::Link`] of the link gets
  /// the style of its text.
  style: TokenStyle,
  /// The text of the link after its start, or after the last image or break in it.
  text: Option<CowStr<'s>>,
  /// Whether the link pushed a token: a part of its text, or an image.
  pushed: bool,
}

impl<'s> OpenLink<'s> {
  fn new(href: CowStr<'s>, title: CowStr<'s>, style: TokenStyle) -> Self {
    Self { href, title: if title.is_empty() { None } else { Some(title) }, style, text: None, pushed: false }
  }

  /// Push the text of the link after its start, or after the last image or break in it, as a [`Token::Link`].
  /// Text that is empty gives no token.
  fn push_text(&mut self, tokens: &mut Vec<Token<'s>>) {
    if let Some(text) = self.text.take().filter(|text| !text.is_empty()) {
      tokens.push(Token::Link { text, href: self.href.clone(), title: self.title.clone(), style: self.style.clone() });
      self.pushed = true;
    }
  }

  /// Change the style of the text of the link to `style`, at the start or the end of an emphasis in the link. The
  /// text before gives a [`Token::Link`] in the style before.
  fn restyle(&mut self, style: &TokenStyle, tokens: &mut Vec<Token<'s>>) {
    self.push_text(tokens);
    self.style = style.clone();
  }

  /// Push inline code in the link as a [`Token::Link`] in the style of code, after the text of the link before it.
  fn push_code(&mut self, code: CowStr<'s>, tokens: &mut Vec<Token<'s>>) {
    self.push_text(tokens);
    let style = TokenStyle { inline_code: true, ..self.style.clone() };
    tokens.push(Token::Link { text: code, href: self.href.clone(), title: self.title.clone(), style });
    self.pushed = true;
  }

  /// The link of an image in the link. The caller pushes the text of the link before the image first.
  fn image_link(&mut self) -> Box<ImageLink<'s>> {
    self.pushed = true;
    Box::new(ImageLink { href: self.href.clone(), title: self.title.clone() })
  }

  /// Give each image of `tokens`, the tokens of an `<img>` tag in the link, the link.
  fn link_images(&mut self, tokens: &mut [Token<'s>]) {
    for token in tokens {
      if let Token::Image { link, .. } = token {
        *link = Some(self.image_link());
      }
    }
  }

  /// Push the last text of the link at its end. A link with no text and no image, such as `[](url)`, gives a
  /// [`Token::Link`] with empty text.
  fn end(mut self, tokens: &mut Vec<Token<'s>>) {
    if self.text.as_ref().is_none_or(|text| text.is_empty()) && !self.pushed {
      tokens.push(Token::Link { text: CowStr::Borrowed(""), href: self.href, title: self.title, style: self.style });
    } else {
      self.push_text(tokens);
    }
  }
}

/// An emphasis that starts or ends in the open `link` changes the style of the text of the link after it to
/// `style`, as on GitHub. In the alt text of an image, at an `image_depth` above 0, the style does not show.
fn restyle_link<'s>(
  link: &mut Option<OpenLink<'s>>,
  image_depth: usize,
  style: &TokenStyle,
  tokens: &mut Vec<Token<'s>>,
) {
  if let Some(link) = link.as_mut().filter(|_| image_depth == 0) {
    link.restyle(style, tokens);
  }
}

/// Push the image at the end of an image tag. In `link`, the text of the link before the image gives a
/// [`Token::Link`] first, and the image holds the link, as in the HTML `<a href="url"><img></a>`.
fn push_image<'s>(
  alt: Option<CowStr<'s>>,
  url: Option<CowStr<'s>>,
  title: Option<CowStr<'s>>,
  link: Option<&mut OpenLink<'s>>,
  tokens: &mut Vec<Token<'s>>,
) {
  let Some(url) = url else { return };
  let link = link.map(|link| {
    link.push_text(tokens);
    link.image_link()
  });
  let alt = alt.unwrap_or_else(|| CowStr::Boxed("".into()));
  tokens.push(Token::Image { alt, url, title, width: None, height: None, link });
}

/// The bytes `range` of `s`, borrowed from the source text when `s` is.
fn substr<'s>(s: &CowStr<'s>, range: Range<usize>) -> CowStr<'s> {
  match s {
    CowStr::Borrowed(s) => CowStr::Borrowed(&s[range]),
    s => CowStr::Boxed(s[range].into()),
  }
}

/// The language of a fence with the info string `info`: its first word, as on GitHub, which a comma also ends, as in
/// the `rust,ignore` of rustdoc. The words after it, such as `ignore` or `title="main.rs"`, are attributes. `None`
/// when the info string starts with neither. A word ends at whitespace as CommonMark has it, which is ASCII.
fn code_language<'s>(info: &CowStr<'s>) -> Option<CowStr<'s>> {
  let start = info.len() - info.trim_start_matches(is_ascii_whitespace).len();
  let len = info[start..].find(|c: char| is_ascii_whitespace(c) || c == ',').unwrap_or(info.len() - start);
  (len > 0).then(|| substr(info, start..start + len))
}

/// Whether `c` is whitespace for CommonMark and pulldown-cmark: a space, a tab, a line feed, a vertical tab, a form
/// feed or a carriage return. `char::is_ascii_whitespace` leaves out the vertical tab.
fn is_ascii_whitespace(c: char) -> bool {
  c == ' ' || ('\t'..='\r').contains(&c)
}

/// Append the tokens of the raw HTML `html` to `tokens`.
///
/// An `<img>` tag with a `src` gives a [`Token::Image`], and a `<br>` tag gives a [`Token::Newline`]. When
/// `html` holds neither tag, it stays one text token, so that each other tag shows as written. When it
/// holds one, the text between the tags gives text tokens, and the parser drops text that holds only
/// whitespace.
fn push_html<'s>(html: CowStr<'s>, style: &TokenStyle, tokens: &mut Vec<Token<'s>>) {
  let mut tags = Vec::new();
  let mut at = 0;
  while let Some(offset) = html[at..].find('<') {
    let start = at + offset;
    match html_tag(&html, start) {
      Some((token, end)) => {
        tags.push((start..end, token));
        at = end;
      }
      None => at = start + 1,
    }
  }
  if tags.is_empty() {
    tokens.push(Token::Text { text: html, style: style.clone() });
    return;
  }
  let mut text_start = 0;
  for (range, token) in tags {
    push_html_text(&html, text_start..range.start, style, tokens);
    tokens.push(token);
    text_start = range.end;
  }
  push_html_text(&html, text_start..html.len(), style, tokens);
}

fn push_html_text<'s>(html: &CowStr<'s>, range: Range<usize>, style: &TokenStyle, tokens: &mut Vec<Token<'s>>) {
  if !html[range.clone()].trim().is_empty() {
    tokens.push(Token::Text { text: substr(html, range), style: style.clone() });
  }
}

/// The token of the `<img>` or `<br>` tag that starts at the byte `start` of `html`, and the byte after
/// the `>` of the tag. `None` for another tag, for an `<img>` tag without a `src`, and for a tag without
/// a `>`.
///
/// The `width` and `height` of an `<img>` tag are in points. The parser ignores a value in percent.
fn html_tag<'s>(html: &CowStr<'s>, start: usize) -> Option<(Token<'s>, usize)> {
  let name_start = start + 1;
  let name_end =
    html[name_start..].find(|c: char| !c.is_ascii_alphanumeric()).map_or(html.len(), |offset| name_start + offset);
  let name = &html[name_start..name_end];
  let is_image = name.eq_ignore_ascii_case("img");
  if !is_image && !name.eq_ignore_ascii_case("br") {
    return None;
  }
  let (attributes, end) = html_attributes(html, name_end)?;
  if !is_image {
    return Some((Token::Newline, end));
  }
  let attribute = |key: &str| {
    attributes.iter().find(|(name, _)| html[name.clone()].eq_ignore_ascii_case(key)).map(|(_, value)| value.clone())
  };
  let size = |key: &str| {
    attribute(key).and_then(|value| value.trim().trim_end_matches("px").parse::<u16>().ok()).filter(|&size| size > 0)
  };
  let url = attribute("src").filter(|url| !url.is_empty())?;
  let token = Token::Image {
    alt: attribute("alt").unwrap_or(CowStr::Borrowed("")),
    url,
    title: attribute("title").filter(|title| !title.is_empty()),
    width: size("width"),
    height: size("height"),
    link: None,
  };
  Some((token, end))
}

/// The byte range of the name of an HTML attribute, and its value.
type HtmlAttribute<'s> = (Range<usize>, CowStr<'s>);

/// The attributes of the tag whose name ends at the byte `at` of `html`, and the byte after the `>` of the
/// tag. `None` when the tag has no `>`.
fn html_attributes<'s>(html: &CowStr<'s>, mut at: usize) -> Option<(Vec<HtmlAttribute<'s>>, usize)> {
  let bytes = html.as_bytes();
  let skip_whitespace = |at: &mut usize| {
    while bytes.get(*at).is_some_and(u8::is_ascii_whitespace) {
      *at += 1;
    }
  };
  let mut attributes = Vec::new();
  loop {
    skip_whitespace(&mut at);
    match *bytes.get(at)? {
      b'>' => return Some((attributes, at + 1)),
      b'/' => {
        at += 1;
        continue;
      }
      _ => {}
    }
    let name_start = at;
    while bytes.get(at).is_some_and(|&b| !b.is_ascii_whitespace() && !matches!(b, b'=' | b'>' | b'/')) {
      at += 1;
    }
    let name = name_start..at;
    skip_whitespace(&mut at);
    if bytes.get(at) != Some(&b'=') {
      attributes.push((name, CowStr::Borrowed("")));
      continue;
    }
    at += 1;
    skip_whitespace(&mut at);
    let value = match *bytes.get(at)? {
      quote @ (b'"' | b'\'') => {
        let value_end = at + 1 + html[at + 1..].find(quote as char)?;
        let value = at + 1..value_end;
        at = value_end + 1;
        value
      }
      _ => {
        let value_start = at;
        while bytes.get(at).is_some_and(|&b| !b.is_ascii_whitespace() && b != b'>') {
          at += 1;
        }
        value_start..at
      }
    };
    attributes.push((name, decode_entities(substr(html, value))));
  }
}

/// `value` with the character references `&lt;`, `&gt;`, `&quot;`, `&#39;` and `&amp;` replaced by their
/// characters. A URL in an HTML attribute writes `&` as `&amp;`.
fn decode_entities(value: CowStr<'_>) -> CowStr<'_> {
  if !value.contains('&') {
    return value;
  }
  let decoded =
    value.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&");
  CowStr::Boxed(decoded.into_boxed_str())
}

/// Close the open constructs of incomplete markdown, such as a reply of an LLM that is still streaming.
///
/// An open construct makes pulldown-cmark show its markers, such as `**` and `[`, as text, or read the rest
/// of the text as part of it. This function finds an open code fence, bold, italic, strikethrough, inline
/// code, link or table header, and appends the markers that close it.
///
/// A marker at the end of the input has no kind until more text arrives. This function
/// removes a last line that holds only block markers, and a run of inline markers at the
/// end. It also removes the URL of an open link, because a partial URL is a different
/// link.
///
/// Returns `Cow::Borrowed` when the text needs no closer, which costs no allocation. Text that
/// ends with a closer, such as `**bold**`, loses the closer to the trailing marker run and gets
/// it back, so it returns `Cow::Owned`.
///
/// ```
/// use egui_markdown::heal;
///
/// assert_eq!(heal("hello"), "hello");
/// assert_eq!(heal("```rust\nlet x = 1;"), "```rust\nlet x = 1;\n```");
/// assert_eq!(heal("~~~python\nprint()"), "~~~python\nprint()\n~~~");
/// assert_eq!(heal("**bold text"), "**bold text**");
/// assert_eq!(heal("_italic"), "_italic_");
/// assert_eq!(heal("[link text"), "[link text]()");
/// assert_eq!(heal("[link](https://exa"), "[link]()");
/// assert_eq!(heal("Intro\n\n-"), "Intro\n\n");
/// assert_eq!(heal("\\*escaped"), "\\*escaped");
/// ```
pub fn heal(s: &str) -> Cow<'_, str> {
  let mut fences = FenceScan::default();
  for line in s.lines() {
    fences.line(line);
  }
  if let Some(fence) = fences.open {
    // Only a run of the same character, at least as long as the opener, closes a fence. The run gets the indent
    // and the quote markers of the opener, with spaces for its list markers, because a run in the first column ends
    // a list item or a quote that holds the fence.
    let mut healed = String::with_capacity(s.len() + fence.indent.len() + fence.len + 1);
    healed.push_str(s);
    if !s.ends_with('\n') {
      healed.push('\n');
    }
    healed.extend(fence.indent.chars().map(|c| if matches!(c, '\t' | '>') { c } else { ' ' }));
    healed.extend(std::iter::repeat_n(fence.marker, fence.len));
    return Cow::Owned(healed);
  }

  let rest = without_marker_run(without_marker_line(s));
  let table_suffix = heal_table(rest);
  // A table separator replaces the inline heal, because the inline scan does not know the cells of a table
  // and can append closers that conflict with the separator.
  let (rest, inline_suffix) = if table_suffix.is_empty() { heal_inline(rest) } else { (rest, String::new()) };

  if table_suffix.is_empty() && inline_suffix.is_empty() {
    return Cow::Borrowed(rest);
  }
  let mut healed = String::with_capacity(rest.len() + table_suffix.len() + inline_suffix.len());
  healed.push_str(rest);
  healed.push_str(&table_suffix);
  healed.push_str(&inline_suffix);
  Cow::Owned(healed)
}

/// The opening run of a fenced code block.
#[derive(Clone, Copy)]
struct Fence<'s> {
  marker: char,
  len: usize,
  /// The text of the line before the run: whitespace, and the markers of the quotes and the list items that hold
  /// the fence.
  indent: &'s str,
}

/// A block that holds the lines after it while each line starts with its marker or indent.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Container {
  /// A block quote, whose lines start with `>`.
  Quote,
  /// A list item, whose lines are indented by this many columns past the content of the container around it.
  Item(usize),
}

/// The fences of a text, one line at a time.
///
/// The scan follows quotes and list items as CommonMark does, by their markers and columns, and it differs from
/// pulldown-cmark in these places:
///
/// - A lazy line of a paragraph does not end its list item or quote, but the scan takes it as the end. A fence later
///   in the item can then look like indented code, and so can a fence in a footnote definition, because the scan does
///   not know footnotes. While such a fence streams, the inline heal can add a closer, such as a backtick for the run
///   of the fence, inside the code. The same happens to an indented code block that starts with a run of backticks.
///   0.2.0 took these runs as fences and added no backtick. A fence in a quote after a lazy line has the quote marker
///   on its line, so the scan finds it.
/// - A list marker that cannot interrupt a paragraph, as in `` Text\n2. ``` ``, still opens an item, so the line
///   shows an empty code block until the next line arrives.
/// - A thematic break made of list markers, such as `- - -`, opens list items, so a run indented 4 columns below it
///   opens a fence.
/// - A line that starts an inline code span after a list marker, such as `` - ```x``` ``, is a fence until its
///   closing run arrives, so it shows an empty code block for a few frames.
/// - A run in an HTML block, as in `` <div>\n``` ``, opens a fence, so heal adds a closing fence, which shows as an
///   empty code block also when the reply is complete.
/// - A lone `\r` ends a line for pulldown-cmark, but not for the scan, which splits lines as `str::lines` does. A
///   `\r` at the end of the text, as when a chunk ends inside a `\r\n`, does end the line.
#[derive(Clone, Default)]
struct FenceScan<'s> {
  /// The open fence.
  open: Option<Fence<'s>>,
  /// The quotes and list items that the next line can be in, outermost first. An open fence is in all of them.
  containers: Vec<Container>,
}

impl<'s> FenceScan<'s> {
  /// Scan `line`.
  ///
  /// A fence opens with a run of 3 or more backticks or tildes, and a backtick fence has no backtick
  /// after its run. It closes with a run of the same character that is at least as long, with nothing
  /// after it. So a backtick run inside a tilde fence, or a short run inside a long fence, is code.
  ///
  /// A run can open a fence after the markers of quotes and list items. A run indented 4 or more columns past the
  /// content column of its container, or past the first column outside one, is a line of an indented code block or
  /// of a paragraph. A line without the `>` of a quote, or a line with text indented less than the content column
  /// of an item, ends the container, and a fence in it. A blank line ends a quote. A closing run indented 4 or more
  /// columns past the content column is code.
  ///
  /// Returns whether `line` is code or the closing run of a fence that was open before it.
  fn line(&mut self, line: &'s str) -> bool {
    let (mut column, mut at) = skip_indent(line, 0, 0);
    // The column where the content of the innermost matched container starts.
    let mut base = 0;
    let mut matched = 0;
    for container in &self.containers {
      match *container {
        Container::Quote => {
          // A blank line can be left of the base after an item, so the marker test comes first.
          if !line[at..].starts_with('>') || column - base >= 4 {
            break;
          }
          (base, column, at) = after_quote_marker(line, at, column);
        }
        // A blank line stays in an item.
        Container::Item(width) => {
          if at < line.len() && column - base < width {
            break;
          }
          base += width;
        }
      }
      matched += 1;
    }
    if let Some(fence) = self.open {
      if matched == self.containers.len() {
        let body = &line[at..];
        let len = body.len() - body.trim_start_matches(fence.marker).len();
        // pulldown-cmark takes only spaces after a closing run, as the scan does. `str::lines` keeps the `\r` of a
        // last line that a chunk ends between `\r` and `\n`, which ends the line.
        let after = body[len..].strip_suffix('\r').unwrap_or(&body[len..]);
        if !body.is_empty() && column - base < 4 && len >= fence.len && after.trim_matches(' ').is_empty() {
          self.open = None;
        }
        return true;
      }
      // The line ends a container of the fence, and the fence ends with no closing run. Code has no lazy lines.
      self.open = None;
    }
    self.containers.truncate(matched);
    if at == line.len() {
      return false;
    }
    while column - base < 4 {
      let body = &line[at..];
      if body.starts_with('>') {
        (base, column, at) = after_quote_marker(line, at, column);
        self.containers.push(Container::Quote);
        if at == line.len() {
          return false;
        }
        continue;
      }
      if let Some(marker) = list_marker_len(body) {
        let marker_end = column + marker;
        (column, at) = skip_indent(line, at + marker, marker_end);
        // After 5 or more columns of space, or none, the content starts 1 column after the marker.
        let content = if at == line.len() || column - marker_end > 4 { marker_end + 1 } else { column };
        self.containers.push(Container::Item(content - base));
        base = content;
        if at == line.len() {
          return false;
        }
        continue;
      }
      let Some(marker) = body.chars().next().filter(|c| matches!(c, '`' | '~')) else { return false };
      let len = body.len() - body.trim_start_matches(marker).len();
      if len >= 3 && !(marker == '`' && body[len..].contains('`')) {
        self.open = Some(Fence { marker, len, indent: &line[..at] });
      }
      return false;
    }
    false
  }
}

/// The content column after the quote marker at byte `at` and column `column` of `line`, and the column and byte
/// after the indent that follows the marker. The marker takes a space or a tab after it as part of it.
fn after_quote_marker(line: &str, at: usize, column: usize) -> (usize, usize, usize) {
  let base = column + 1 + usize::from(matches!(line.as_bytes().get(at + 1), Some(b' ' | b'\t')));
  let (column, at) = skip_indent(line, at + 1, column + 1);
  (base, column, at)
}

/// The column and byte after the spaces and tabs of `line` from byte `at`, which is at column `column`.
fn skip_indent(line: &str, mut at: usize, mut column: usize) -> (usize, usize) {
  for byte in line[at..].bytes() {
    match byte {
      b' ' => column += 1,
      b'\t' => column += 4 - column % 4,
      _ => break,
    }
    at += 1;
  }
  (column, at)
}

/// The length of the list marker at the start of `body`: a bullet, or 1 to 9 digits and a `.` or `)`, then a
/// space, a tab or the end of the line.
fn list_marker_len(body: &str) -> Option<usize> {
  let digits = body.len() - body.trim_start_matches(|c: char| c.is_ascii_digit()).len();
  let len = match digits {
    0 if body.starts_with(['-', '*', '+']) => 1,
    1..=9 if body[digits..].starts_with(['.', ')']) => digits + 1,
    _ => return None,
  };
  matches!(body.as_bytes().get(len), None | Some(b' ' | b'\t')).then_some(len)
}

/// `s` without its last line when that line holds only block markers, or when that line is a
/// table row that does not render as a row yet.
///
/// Such a line has no kind until the line is complete. `-` can become a list item, a setext
/// underline or a rule, and a setext underline changes the kind of the line above it.
fn without_marker_line(s: &str) -> &str {
  if s.ends_with('\n') {
    return s;
  }
  let start = s.rfind('\n').map_or(0, |newline| newline + 1);
  if is_marker_line(&s[start..]) || is_partial_table_line(&s[..start], &s[start..]) {
    &s[..start]
  } else {
    s
  }
}

/// An incomplete line that starts with `|`, where `before` is the text above the line.
///
/// Above the separator, the line is a header or a separator, and the parser makes a table only
/// from a complete header and separator. Below the separator, the parser makes a row only after a
/// cell starts.
fn is_partial_table_line(before: &str, line: &str) -> bool {
  let body = line.trim();
  if !body.starts_with('|') {
    return false;
  }
  let below_separator =
    before.lines().rev().take_while(|line| !line.trim().is_empty()).any(|line| is_full_separator(line.trim()));
  !below_separator || body == "|"
}

/// A line with a maximum indent of 3 spaces that holds only block markers: a rule or setext
/// underline, a heading marker, a quote marker, or a list marker with an optional empty task box.
fn is_marker_line(line: &str) -> bool {
  let body = line.trim_start_matches(' ');
  if line.len() - body.len() > 3 {
    return false;
  }
  let body = body.trim_end_matches(' ');
  if body.is_empty() {
    return false;
  }
  if body.chars().all(|c| matches!(c, '-' | '=' | '*' | '_' | '+' | ' '))
    || body.chars().all(|c| c == '#')
    || body.chars().all(|c| matches!(c, '>' | ' '))
  {
    return true;
  }
  let Some(rest) = strip_list_marker(body) else { return false };
  matches!(rest.trim_start_matches(' '), "" | "[" | "[x" | "[X" | "[ ]" | "[x]" | "[X]")
}

/// `body` after a bullet, or after 1 to 9 digits and an optional `.` or `)`.
fn strip_list_marker(body: &str) -> Option<&str> {
  if let Some(rest) = body.strip_prefix(['-', '*', '+']) {
    return Some(rest);
  }
  let digits = body.len() - body.trim_start_matches(|c: char| c.is_ascii_digit()).len();
  if !(1..=9).contains(&digits) {
    return None;
  }
  let rest = &body[digits..];
  Some(rest.strip_prefix(['.', ')']).unwrap_or(rest))
}

/// `s` without the run of inline markers at its end.
///
/// A marker with no content after it heals to a pair of markers. The pair can parse as a rule,
/// as in `****`, or show as literal text. A run at the end of an inline code span is text, and
/// it shows when the next character arrives.
fn without_marker_run(s: &str) -> &str {
  let last_line = s[s.rfind('\n').map_or(0, |newline| newline + 1)..].trim_start_matches([' ', '\t', '>']);
  if last_line.starts_with("```") || last_line.starts_with("~~~") || ends_with_footnote_ref(s) {
    return s;
  }
  s.trim_end_matches(['*', '_', '~', '`', '[', ']', '\\'])
}

/// Whether `s` ends with a complete footnote reference such as `[^1]`, which no later text changes.
fn ends_with_footnote_ref(s: &str) -> bool {
  let Some(body) = s.strip_suffix(']') else { return false };
  body.rfind("[^").is_some_and(|start| {
    let label = &body[start + 2..];
    !label.is_empty() && !label.contains([']', '[']) && !label.contains(char::is_whitespace)
  })
}

/// The input to keep, and the closers to append to it.
///
/// When the input ends inside a link URL, the input to keep ends before the `(`. The closers
/// then start with `()`, so the link has an empty href until its `)` arrives. Links and images nest, as
/// in the linked image `[![logo](logo.png)](https://site)`. Each open image gets its own `]()`, and so does
/// the innermost open link, because a link cannot hold a link: a `[` before it stays text.
fn heal_inline(s: &str) -> (&str, String) {
  let mut fences = FenceScan::default();
  let mut in_inline_code = false;
  let mut open_star_bold = false;
  let mut open_star_italic = false;
  let mut open_under_bold = false;
  let mut open_under_italic = false;
  let mut open_strike = false;
  // The open `[` of links and `![` of images, innermost last.
  let mut brackets: Vec<Bracket> = Vec::new();
  // A link `[` below this index is inactive: a link formed after it, so it can no longer open a link.
  let mut inactive_below = 0;
  let mut in_link_url = false;
  let mut in_link_title = false;
  let mut link_paren_depth: u32 = 0;
  let mut url_start = 0;
  let mut line_start = 0;

  for raw in s.split_inclusive('\n') {
    let line_offset = line_start;
    line_start += raw.len();
    let line = raw.strip_suffix('\n').map_or(raw, |line| line.strip_suffix('\r').unwrap_or(line));
    let trimmed = line.trim();
    if fences.line(line) || fences.open.is_some() {
      continue;
    }
    // A blank line, also in a quote, ends the paragraph, and no inline construct continues past it.
    if trimmed.trim_start_matches(['>', ' ', '\t']).is_empty() {
      open_star_bold = false;
      open_star_italic = false;
      open_under_bold = false;
      open_under_italic = false;
      open_strike = false;
      in_inline_code = false;
      brackets.clear();
      in_link_url = false;
      in_link_title = false;
      continue;
    }
    // A heading is one line, and a list item starts a new paragraph, so no link continues into them.
    let heading = is_atx_heading(trimmed);
    if heading || starts_list_item(trimmed) {
      brackets.clear();
    }

    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    // The byte after the last backslash escape, so that an escaped `!` does not open an image.
    let mut escape_end = 0;

    while i < len {
      let c = bytes[i];

      // Backslash escape: skip the next character.
      if c == b'\\' && i + 1 < len {
        i += 2;
        escape_end = i;
        continue;
      }

      // Inside inline code, only backtick can close it.
      if in_inline_code {
        if c == b'`' {
          in_inline_code = false;
        }
        i += 1;
        continue;
      }

      if c == b'`' {
        in_inline_code = true;
        i += 1;
        continue;
      }

      // Inside link URL, track paren nesting and title quotes.
      if in_link_url {
        if c == b'"' {
          in_link_title = !in_link_title;
        } else if !in_link_title {
          if c == b'(' {
            link_paren_depth += 1;
          } else if c == b')' {
            if link_paren_depth > 0 {
              link_paren_depth -= 1;
            } else {
              in_link_url = false;
              in_link_title = false;
            }
          }
        }
        i += 1;
        continue;
      }

      // Emphasis runs. A run opens only when a non-space character follows it, and closes only when a
      // non-space character comes before it, so a `* ` bullet or the `*` in `2 * 3` opens nothing.
      if c == b'*' || c == b'_' || c == b'~' {
        let run = bytes[i..].iter().take_while(|&&b| b == c).count();
        let before = i.checked_sub(1).map(|at| bytes[at]);
        let after = bytes.get(i + run).copied();
        let can_open = after.is_some_and(|b| !b.is_ascii_whitespace());
        let can_close = before.is_some_and(|b| !b.is_ascii_whitespace());
        // CommonMark: an underscore run between two alphanumerics is inside a word, and is not emphasis.
        let intraword =
          before.is_some_and(|b| b.is_ascii_alphanumeric()) && after.is_some_and(|b| b.is_ascii_alphanumeric());
        match (c, run) {
          (b'~', 2) => toggle_emphasis(&mut open_strike, can_open, can_close),
          (b'~', _) => {}
          (b'_', _) if intraword => {}
          (b'*', 1) => toggle_emphasis(&mut open_star_italic, can_open, can_close),
          (b'*', 2) => toggle_emphasis(&mut open_star_bold, can_open, can_close),
          (b'*', _) => {
            toggle_emphasis(&mut open_star_bold, can_open, can_close);
            toggle_emphasis(&mut open_star_italic, can_open, can_close);
          }
          (_, 1) => toggle_emphasis(&mut open_under_italic, can_open, can_close),
          (_, 2) => toggle_emphasis(&mut open_under_bold, can_open, can_close),
          _ => {
            toggle_emphasis(&mut open_under_bold, can_open, can_close);
            toggle_emphasis(&mut open_under_italic, can_open, can_close);
          }
        }
        i += run;
        continue;
      }

      // Links: [text](url), but not footnote refs [^label].
      if c == b'[' {
        // Detect footnote reference [^ and skip it.
        if i + 1 < len && bytes[i + 1] == b'^' {
          // Skip past the closing ] if present.
          i += 2;
          while i < len && bytes[i] != b']' {
            i += 1;
          }
          if i < len {
            i += 1; // skip ]
          }
          continue;
        }
        let image = i > 0 && bytes[i - 1] == b'!' && escape_end != i;
        brackets.push(if image { Bracket::Image } else { Bracket::Link });
        i += 1;
        continue;
      }
      if c == b']' && !brackets.is_empty() {
        let at = brackets.len() - 1;
        let bracket = brackets.pop();
        let active = bracket == Some(Bracket::Image) || at >= inactive_below;
        if active && i + 1 < len && bytes[i + 1] == b'(' {
          if bracket == Some(Bracket::Link) {
            inactive_below = at;
          }
          in_link_url = true;
          link_paren_depth = 0;
          url_start = line_offset + i + 1;
          i += 2;
          continue;
        }
        // A `]` that does not start a URL closes the open links back to the innermost image. Text such as
        // `[0, 1) or [2, 3]` then gives no link.
        if active {
          while brackets.last() == Some(&Bracket::Link) {
            brackets.pop();
          }
        }
        inactive_below = inactive_below.min(brackets.len());
        i += 1;
        continue;
      }

      i += 1;
    }
    if heading {
      brackets.clear();
    }
    inactive_below = inactive_below.min(brackets.len());
  }

  let mut suffix = String::new();
  let mut kept = s;
  if in_link_url {
    // A backtick in the URL opened this inline code, and the cut removes the backtick.
    in_inline_code = false;
    kept = &s[..url_start];
    suffix.push_str("()");
  }
  if in_inline_code {
    suffix.push('`');
  }
  let mut closed_link = false;
  for (at, bracket) in brackets.iter().enumerate().rev() {
    let close = match bracket {
      Bracket::Image => true,
      Bracket::Link => !closed_link && at >= inactive_below,
    };
    if close {
      closed_link |= *bracket == Bracket::Link;
      suffix.push_str("]()");
    }
  }
  if open_star_italic {
    suffix.push('*');
  }
  if open_star_bold {
    suffix.push_str("**");
  }
  if open_under_italic {
    suffix.push('_');
  }
  if open_under_bold {
    suffix.push_str("__");
  }
  if open_strike {
    suffix.push_str("~~");
  }
  (kept, suffix)
}

/// An open `[` of a link, or `![` of an image, in [`heal_inline`].
#[derive(Clone, Copy, PartialEq, Eq)]
enum Bracket {
  Link,
  Image,
}

/// Whether the trimmed `line` is an ATX heading, such as `# Title`.
fn is_atx_heading(line: &str) -> bool {
  let hashes = line.len() - line.trim_start_matches('#').len();
  (1..=6).contains(&hashes) && line[hashes..].chars().next().is_none_or(|c| c == ' ' || c == '\t')
}

/// Whether the trimmed `line` starts a list item: a bullet, or 1 to 9 digits and `.` or `)`, then a space.
fn starts_list_item(line: &str) -> bool {
  let rest = match line.strip_prefix(['-', '*', '+']) {
    Some(rest) => rest,
    None => {
      let digits = line.len() - line.trim_start_matches(|c: char| c.is_ascii_digit()).len();
      if !(1..=9).contains(&digits) {
        return false;
      }
      let Some(rest) = line[digits..].strip_prefix(['.', ')']) else { return false };
      rest
    }
  };
  rest.starts_with([' ', '\t'])
}

/// Open the emphasis when it is closed and the run can open it, and close it when it is open and the
/// run can close it.
fn toggle_emphasis(open: &mut bool, can_open: bool, can_close: bool) {
  if *open {
    if can_close {
      *open = false;
    }
  } else if can_open {
    *open = true;
  }
}

/// The separator to append when the last line of `s` is a complete table header with no separator, or an
/// empty string.
fn heal_table(s: &str) -> String {
  let lines: Vec<&str> = s.lines().collect();
  if lines.is_empty() {
    return String::new();
  }

  // When the text ends with a blank line, the last line is empty and gets no separator. The blank line ends
  // the block, so a separator after it would show as text.
  let last_idx = lines.len() - 1;
  let last = lines[last_idx].trim();

  // The last line is a header row when no separator comes before it in its block.
  if is_table_row(last) && !is_separator_like(last) {
    for i in (0..last_idx).rev() {
      let line = lines[i].trim();
      if line.is_empty() {
        break;
      }
      if is_full_separator(line) {
        return String::new(); // A body row of a table.
      }
    }
    let cols = count_table_columns(last);
    if cols >= 2 {
      let newline = if s.ends_with('\n') { "" } else { "\n" };
      return format!("{newline}|{}", "---|".repeat(cols));
    }
  }

  String::new()
}

/// A line with the form of a table row. It starts and ends with `|`, and it has at least
/// two cells.
fn is_table_row(line: &str) -> bool {
  line.starts_with('|') && line.ends_with('|') && line.matches('|').count() >= 3
}

/// A line that starts with `|` and holds only the characters of a table separator: `|`, `-`, `:` and space.
fn is_separator_like(line: &str) -> bool {
  !line.is_empty() && line.starts_with('|') && line.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
}

/// A complete separator line: it has a `-` and at least two cells.
fn is_full_separator(line: &str) -> bool {
  is_separator_like(line) && line.contains('-') && line.matches('|').count() >= 3
}

/// The cells of a row that starts and ends with `|`, counting empty cells. An escaped `\|` is text
/// inside a cell.
fn count_table_columns(row: &str) -> usize {
  row.replace("\\|", "").matches('|').count().saturating_sub(1)
}

/// End the row of the last token, and add a blank row after it, as between two blocks. At the start of the
/// tokens, add nothing.
fn ensure_double_newline(tokens: &mut Vec<Token<'_>>) {
  if tokens.is_empty() {
    return;
  }
  if !matches!(tokens.last(), Some(Token::Newline)) {
    tokens.push(Token::Newline);
    tokens.push(Token::Newline);
  } else if tokens.len() > 1 && !matches!(tokens.get(tokens.len() - 2), Some(Token::Newline)) {
    tokens.push(Token::Newline);
  }
}

/// End the row of the last token.
fn ensure_newline(tokens: &mut Vec<Token<'_>>) {
  if tokens.is_empty() || !matches!(tokens.last(), Some(Token::Newline)) {
    tokens.push(Token::Newline);
  }
}

/// Put a blank row before the row of the list markers and the task list box at the end of `tokens`, when a single
/// newline ends the row before them. The tokens of an item start with its marker, so the blank row comes before
/// the item.
fn blank_row_before_markers(tokens: &mut Vec<Token<'_>>) {
  let row_start = tokens
    .iter()
    .rposition(|token| !matches!(token, Token::ListMarker { .. } | Token::TaskListMarker { .. }))
    .map_or(0, |at| at + 1);
  let single_newline =
    row_start >= 1 && tokens[row_start - 1].is_newline() && (row_start < 2 || !tokens[row_start - 2].is_newline());
  if single_newline {
    tokens.insert(row_start, Token::Newline);
  }
}

/// Start a paragraph, or an HTML block when `paragraph` is false, in `item_depth` list items and `list_depth`
/// lists.
fn start_text_block(tokens: &mut Vec<Token<'_>>, paragraph: bool, item_depth: usize, list_depth: usize) {
  let in_list_item = item_depth > 0;
  let after_header_in_list = in_list_item
    && tokens.last().is_some_and(|token| matches!(token, Token::Text { style, .. } if style.heading.is_some()));

  let last = tokens.last();
  if paragraph && in_list_item && matches!(last, Some(Token::ListMarker { .. } | Token::TaskListMarker { .. })) {
    // The text of an item starts on the row of its marker. Only the items of a loose list start with a
    // paragraph, and these have the space between two paragraphs above them, as on GitHub. An HTML block that
    // starts an item does not make the list loose.
    blank_row_before_markers(tokens);
  } else if matches!(last, Some(Token::ListMarker { .. } | Token::TaskListMarker { .. } | Token::FootnoteDef { .. })) {
    // The text of a footnote starts on the row of its label.
  } else if after_header_in_list {
    ensure_newline(tokens);
  } else if in_list_item {
    // A later block of a loose item starts its own row, at the x of the item text. A marker with no text
    // sets that x.
    ensure_double_newline(tokens);
    tokens.push(Token::ListMarker { marker: CowStr::Borrowed(""), indent_level: list_depth });
  } else {
    ensure_double_newline(tokens);
  }
}

/// Parse markdown into a list of [`Token`]s.
///
/// The parser reads CommonMark with the GitHub tables, strikethrough, footnotes and task lists, and the HTML
/// tags `<img>` and `<br>`.
pub fn parse<'s>(s: &'s str) -> Markdown<'s> {
  let mut tokens = Vec::new();
  parse_into(s, &mut tokens, None);
  Markdown { s, tokens }
}

/// Parse `s` and append its tokens to `tokens`. The tokens already there are the tokens of the text
/// before `s`, and the last two of them set the breaks before the first block of `s`.
///
/// With `scan`, also note the number of tokens before each line of its candidates where a block starts at the top
/// level, the link reference definitions and the footnote definitions, and the uses of link references. A reference
/// to a label that the text does not define gets the definition from the [`Labels`] of the text before `s`.
fn parse_into<'s>(s: &'s str, tokens: &mut Vec<Token<'s>>, scan: Option<(&mut TailScan, &Labels)>) {
  #[cfg(test)]
  tests::PARSES.with(|count| count.set(count.get() + 1));
  let mut options = Options::empty();
  options.insert(Options::ENABLE_STRIKETHROUGH);
  options.insert(Options::ENABLE_TABLES);
  options.insert(Options::ENABLE_FOOTNOTES);
  options.insert(Options::ENABLE_TASKLISTS);

  let (mut scan, kept) = scan.unzip();
  // A reference with no definition in `s`, as in `[a]`, gets the definition of the text before `s`, or is text, and a
  // later definition can make it a link.
  let mut broken = Vec::new();
  let mut on_broken = |link: BrokenLink<'s>| -> Option<(CowStr<'s>, CowStr<'s>)> {
    let kept = kept?;
    let label = Label::new(false, &link.reference);
    let target = kept.defined.get(&label).map(|(dest, title)| (dest.clone().into(), title.clone().into()));
    broken.push((link.span.start, label));
    target
  };
  let parser = Parser::new_with_broken_link_callback(s, options, Some(&mut on_broken));
  if let Some(scan) = scan.as_deref_mut() {
    for (label, definition) in parser.reference_definitions().iter() {
      let title = definition.title.as_deref().unwrap_or_default();
      scan.definitions.push((
        definition.span.start,
        Label::new(false, label),
        (definition.dest.to_string(), title.into()),
      ));
    }
  }

  let mut current_style = TokenStyle::default();
  let mut link: Option<OpenLink> = None;
  let mut in_code_block = false;
  // Whether the code block that the parser is in gave text. pulldown-cmark gives no text for a fence with no
  // lines, so the end of such a block gives its empty token.
  let mut code_block_has_text = false;
  // Images nest in the alt text of an image, so this counts the open images. The outermost image is the
  // image, and the text of the images in it is its alt text, as CommonMark says.
  let mut image_depth = 0usize;
  let mut current_code_language: Option<CowStr> = None;
  let mut image_alt = None;
  let mut image_url = None;
  let mut image_title: Option<CowStr> = None;
  // pulldown-cmark gives an HTML block as one event for each line, and a tag can continue on the next line.
  let mut html_block: Option<CowStr> = None;
  let mut list_stack: Vec<ListInfo> = Vec::new();
  // Items nest, so this counts the open items rather than holding a flag that an inner item would clear.
  let mut item_depth = 0usize;
  // A quote lays out its blocks from its own left edge, so in a quote the items and the lists count from the
  // quote: `item_depth` counts the items in the innermost quote, and `list_base` is the number of lists around
  // that quote. Each open quote keeps the two counts of the text around it.
  let mut list_base = 0usize;
  let mut quote_stack: Vec<(usize, usize)> = Vec::new();

  let mut in_table = false;
  let mut table_alignments: Vec<Alignment> = Vec::new();
  let mut table_headers: Vec<Vec<Token<'s>>> = Vec::new();
  let mut table_rows: Vec<Vec<Vec<Token<'s>>>> = Vec::new();
  let mut current_row: Vec<Vec<Token<'s>>> = Vec::new();
  let mut current_cell: Vec<Token<'s>> = Vec::new();
  let mut in_table_head = false;

  let is_last_token_list_marker =
    |tokens: &[Token]| -> bool { matches!(tokens.last(), Some(Token::ListMarker { .. })) };

  for (event, range) in TextMergeWithOffset::new(parser.into_offset_iter()) {
    if let Some(scan) = scan.as_deref_mut() {
      scan.note(&event, range.start, tokens.len());
    }
    // In a table, the tokens go into the current cell.
    if in_table {
      match &event {
        Event::Start(Tag::TableHead) => {
          in_table_head = true;
          current_row = Vec::new();
          continue;
        }
        Event::End(TagEnd::TableHead) => {
          in_table_head = false;
          table_headers = std::mem::take(&mut current_row);
          continue;
        }
        Event::Start(Tag::TableRow) => {
          current_row = Vec::new();
          continue;
        }
        Event::End(TagEnd::TableRow) => {
          if !in_table_head {
            table_rows.push(std::mem::take(&mut current_row));
          } else {
            current_row.clear();
          }
          continue;
        }
        Event::Start(Tag::TableCell) => {
          current_cell = Vec::new();
          continue;
        }
        Event::End(TagEnd::TableCell) => {
          current_row.push(std::mem::take(&mut current_cell));
          continue;
        }
        Event::End(TagEnd::Table) => {
          in_table = false;
          ensure_double_newline(tokens);
          tokens.push(Token::Table(TableData {
            alignments: std::mem::take(&mut table_alignments),
            headers: std::mem::take(&mut table_headers),
            rows: std::mem::take(&mut table_rows),
          }));
          continue;
        }
        Event::Text(text) => {
          if image_depth > 0 {
            append_text(&mut image_alt, text.clone());
          } else if let Some(link) = &mut link {
            append_text(&mut link.text, text.clone());
          } else {
            current_cell.push(Token::Text { text: text.clone(), style: current_style.clone() });
          }
          continue;
        }
        // A `<br>` or an `<img>` in a link comes after the text of the link before it, and the image holds the
        // link.
        Event::InlineHtml(html) => {
          if let Some((mut token, _)) = html_tag(html, 0).filter(|_| image_depth == 0) {
            if let Some(link) = &mut link {
              link.push_text(&mut current_cell);
              link.link_images(std::slice::from_mut(&mut token));
            }
            current_cell.push(token);
          }
          continue;
        }
        Event::Start(Tag::Image { dest_url, title, .. }) => {
          if image_depth == 0 {
            image_url = Some(dest_url.clone());
            image_title = if title.is_empty() { None } else { Some(title.clone()) };
          }
          image_depth += 1;
          continue;
        }
        Event::End(TagEnd::Image) => {
          image_depth = image_depth.saturating_sub(1);
          if image_depth == 0 {
            push_image(image_alt.take(), image_url.take(), image_title.take(), link.as_mut(), &mut current_cell);
          }
          continue;
        }
        Event::Code(text) => {
          if image_depth > 0 {
            append_text(&mut image_alt, text.clone());
          } else if let Some(link) = &mut link {
            append_text(&mut link.text, text.clone());
          } else {
            current_cell.push(Token::Text {
              text: text.clone(),
              style: TokenStyle { inline_code: true, ..current_style.clone() },
            });
          }
          continue;
        }
        Event::Start(Tag::Strong) => {
          current_style.bold = true;
          continue;
        }
        Event::End(TagEnd::Strong) => {
          current_style.bold = false;
          continue;
        }
        Event::Start(Tag::Emphasis) => {
          current_style.italic = true;
          continue;
        }
        Event::End(TagEnd::Emphasis) => {
          current_style.italic = false;
          continue;
        }
        Event::Start(Tag::Strikethrough) => {
          current_style.strikethrough = true;
          continue;
        }
        Event::End(TagEnd::Strikethrough) => {
          current_style.strikethrough = false;
          continue;
        }
        Event::SoftBreak => {
          if let Some(link) = &mut link {
            append_text(&mut link.text, CowStr::Borrowed(" "));
          } else {
            current_cell.push(Token::Text { text: CowStr::Borrowed(" "), style: current_style.clone() });
          }
          continue;
        }
        Event::HardBreak => {
          if let Some(link) = &mut link {
            link.push_text(&mut current_cell);
          }
          current_cell.push(Token::Newline);
          continue;
        }
        // CommonMark makes a link in the description of an image part of the alt text.
        Event::Start(Tag::Link { dest_url, title, .. }) => {
          if image_depth == 0 {
            link = Some(OpenLink::new(dest_url.clone(), title.clone(), current_style.clone()));
          }
          continue;
        }
        Event::End(TagEnd::Link) => {
          if image_depth == 0 {
            if let Some(link) = link.take() {
              link.end(&mut current_cell);
            }
          }
          continue;
        }
        _ => {
          continue;
        }
      }
    }

    match event {
      Event::Text(text) => {
        if image_depth > 0 {
          append_text(&mut image_alt, text);
        } else if let Some(link) = &mut link {
          append_text(&mut link.text, text);
        } else if in_code_block {
          code_block_has_text = true;
          tokens.push(Token::CodeBlock { text: trim_end_newlines(text), language: current_code_language.clone() });
        } else {
          tokens.push(Token::Text { text, style: current_style.clone() });
        }
      }

      Event::Html(html) => {
        append_text(&mut html_block, html);
      }

      // In a link, a tag other than `<br>` and `<img>` is text of the link. The break of a `<br>` comes after the
      // text of the link before it, and the image of an `<img>` holds the link.
      Event::InlineHtml(html) => match &mut link {
        Some(link) => {
          let mut html_tokens = Vec::new();
          push_html(html, &current_style, &mut html_tokens);
          if let [Token::Text { text, .. }] = html_tokens.as_mut_slice() {
            append_text(&mut link.text, std::mem::replace(text, CowStr::Borrowed("")));
          } else {
            link.push_text(tokens);
            link.link_images(&mut html_tokens);
            tokens.append(&mut html_tokens);
          }
        }
        None => push_html(html, &current_style, tokens),
      },

      Event::Code(text) => {
        if image_depth > 0 {
          append_text(&mut image_alt, text);
        } else if let Some(link) = &mut link {
          link.push_code(text, tokens);
        } else {
          // Inline code keeps the style around it, so code inside a heading has the size of the heading.
          let code_style = TokenStyle { inline_code: true, ..current_style.clone() };
          tokens.push(Token::Text { text, style: code_style });
        }
      }

      Event::SoftBreak => {
        if image_depth > 0 {
          append_text(&mut image_alt, CowStr::Borrowed(" "));
        } else if let Some(link) = &mut link {
          append_text(&mut link.text, CowStr::Borrowed(" "));
        } else {
          tokens.push(Token::Text { text: CowStr::Borrowed(" "), style: current_style.clone() });
        }
      }
      // A hard break in a link comes after the text of the link before it.
      Event::HardBreak => {
        if let Some(link) = &mut link {
          link.push_text(tokens);
        }
        tokens.push(Token::Newline);
      }

      Event::Rule => {
        ensure_double_newline(tokens);
        tokens.push(Token::HorizontalRule);
        // The rule ends its row, so text after it, such as an HTML block, starts a row of its own.
        tokens.push(Token::Newline);
      }

      Event::TaskListMarker(checked) => {
        let indent_level = list_stack.len() - list_base;
        tokens.push(Token::TaskListMarker { checked, indent_level });
      }

      Event::FootnoteReference(label) => {
        tokens.push(Token::FootnoteRef { label });
      }

      Event::Start(tag) => match tag {
        Tag::Paragraph => start_text_block(tokens, true, item_depth, list_stack.len() - list_base),
        // An HTML block shows as written, as a block of its own, like a paragraph.
        Tag::HtmlBlock => start_text_block(tokens, false, item_depth, list_stack.len() - list_base),
        Tag::CodeBlock(code_block_kind) => {
          if item_depth > 0 && is_last_token_list_marker(tokens) {
            // A code block on the line of a marker starts on the row of the marker, at the x of the item text.
            // A blank row above the row holds the space above the block.
            blank_row_before_markers(tokens);
          } else {
            ensure_double_newline(tokens);
            if item_depth > 0 {
              // A code block in an item starts a row of its own, at the x of the item text, as a later
              // paragraph of the item does. A marker with no text sets that x.
              tokens
                .push(Token::ListMarker { marker: CowStr::Borrowed(""), indent_level: list_stack.len() - list_base });
            }
          }

          current_code_language = match code_block_kind {
            pulldown_cmark::CodeBlockKind::Fenced(info) => code_language(&info),
            pulldown_cmark::CodeBlockKind::Indented => None,
          };
          in_code_block = true;
          code_block_has_text = false;
        }
        Tag::List(start) => {
          let is_ordered = start.is_some();
          let number = start.unwrap_or(1);
          // pulldown-cmark does not give the delimiter, so it comes from the marker of the first item.
          let delimiter = ordered_delimiter(&s[range.start..]);
          list_stack.push(ListInfo { is_ordered, number, delimiter });

          if !is_last_token_list_marker(tokens) {
            if list_stack.len() - list_base == 1 || matches!(tokens.last(), Some(Token::CodeBlock { .. })) {
              ensure_double_newline(tokens);
            } else {
              ensure_newline(tokens);
            }
          }
        }
        Tag::Item => {
          if matches!(tokens.last(), Some(Token::CodeBlock { .. })) {
            // A blank row separates a code block from the next item, as it separates two blocks.
            ensure_double_newline(tokens);
          } else if !tokens.is_empty() {
            ensure_newline(tokens);
          }
          item_depth += 1;
          let indent_level = list_stack.len() - list_base;
          let marker: CowStr = if let Some(list_info) = list_stack.last_mut() {
            if list_info.is_ordered {
              let marker = format!("{}{} ", list_info.number, list_info.delimiter);
              list_info.number += 1;
              CowStr::Boxed(marker.into())
            } else {
              CowStr::Borrowed("• ")
            }
          } else {
            CowStr::Borrowed("  • ")
          };
          tokens.push(Token::ListMarker { marker, indent_level });
        }
        Tag::Heading { level, .. } => {
          let after_list_marker = is_last_token_list_marker(tokens);
          if !after_list_marker && item_depth == 0 {
            ensure_double_newline(tokens);
          }
          current_style.heading = Some(level as u8);
        }
        Tag::Emphasis => {
          current_style.italic = true;
          restyle_link(&mut link, image_depth, &current_style, tokens);
        }
        Tag::Strong => {
          current_style.bold = true;
          restyle_link(&mut link, image_depth, &current_style, tokens);
        }
        Tag::Strikethrough => {
          current_style.strikethrough = true;
          restyle_link(&mut link, image_depth, &current_style, tokens);
        }
        // CommonMark makes a link in the description of an image part of the alt text.
        Tag::Link { dest_url, title, .. } => {
          if image_depth == 0 {
            if matches!(tokens.last(), Some(Token::Link { .. })) {
              // An empty text between two links next to each other keeps them apart, since the tokens of one link
              // are the link tokens next to each other. It adds nothing to the layout.
              tokens.push(Token::Text { text: CowStr::Borrowed(""), style: current_style.clone() });
            }
            link = Some(OpenLink::new(dest_url, title, current_style.clone()));
          }
        }
        Tag::Image { dest_url, title, .. } => {
          if image_depth == 0 {
            image_url = Some(dest_url);
            image_title = if title.is_empty() { None } else { Some(title) };
          }
          image_depth += 1;
        }
        Tag::BlockQuote(_) => {
          if item_depth > 0 && !is_last_token_list_marker(tokens) {
            // A quote in an item starts at the x of the item text, as a later paragraph of the item does. A marker
            // with no text sets that x. The label renders the quote as a block, which starts a row of its own.
            tokens.push(Token::ListMarker { marker: CowStr::Borrowed(""), indent_level: list_stack.len() - list_base });
          }
          quote_stack.push((item_depth, list_base));
          item_depth = 0;
          list_base = list_stack.len();
          tokens.push(Token::BlockquoteStart);
        }
        Tag::Table(alignments) => {
          in_table = true;
          table_alignments = alignments
            .into_iter()
            .map(|a| match a {
              pulldown_cmark::Alignment::None => Alignment::None,
              pulldown_cmark::Alignment::Left => Alignment::Left,
              pulldown_cmark::Alignment::Center => Alignment::Center,
              pulldown_cmark::Alignment::Right => Alignment::Right,
            })
            .collect();
          table_headers = Vec::new();
          table_rows = Vec::new();
        }
        Tag::FootnoteDefinition(label) => {
          ensure_double_newline(tokens);
          tokens.push(Token::FootnoteDef { label });
        }
        _ => {}
      },

      Event::End(tag) => match tag {
        TagEnd::CodeBlock => {
          if !code_block_has_text {
            tokens.push(Token::CodeBlock { text: CowStr::Borrowed(""), language: current_code_language.take() });
          }
          in_code_block = false;
          current_code_language = None;
        }
        TagEnd::Paragraph => {}
        TagEnd::Item => {
          item_depth = item_depth.saturating_sub(1);
        }
        TagEnd::List(_) => {
          list_stack.pop();
        }
        TagEnd::Heading(_) => {
          current_style.heading = None;
        }
        TagEnd::Emphasis => {
          current_style.italic = false;
          restyle_link(&mut link, image_depth, &current_style, tokens);
        }
        TagEnd::Strong => {
          current_style.bold = false;
          restyle_link(&mut link, image_depth, &current_style, tokens);
        }
        TagEnd::Strikethrough => {
          current_style.strikethrough = false;
          restyle_link(&mut link, image_depth, &current_style, tokens);
        }
        TagEnd::Link => {
          if image_depth == 0 {
            if let Some(link) = link.take() {
              link.end(tokens);
            }
          }
        }
        TagEnd::Image => {
          image_depth = image_depth.saturating_sub(1);
          if image_depth == 0 {
            push_image(image_alt.take(), image_url.take(), image_title.take(), link.as_mut(), tokens);
          }
        }
        TagEnd::HtmlBlock => {
          // The row of the last line ends with the block.
          if let Some(html) = html_block.take().map(trim_end_newlines) {
            push_html(html, &current_style, tokens);
          }
        }
        TagEnd::BlockQuote(_) => {
          tokens.push(Token::BlockquoteEnd);
          (item_depth, list_base) = quote_stack.pop().unwrap_or_default();
        }
        _ => {}
      },

      _ => {}
    }
  }
  if let Some(scan) = scan {
    scan.indices.resize(scan.candidates.len(), None);
    scan.uses.append(&mut broken);
  }
}

/// A line where a parse can start again, with no state from the text before it.
///
/// The line starts in the first column, after a blank line, outside a code fence, and it does not start a list item
/// or a quote, so heal changes no text before it. And the parse of the text, by pulldown-cmark, starts a block at
/// the top level on the line: every block before it is closed there, a code block, an HTML block, a list, a quote and
/// a footnote definition alike, and no block after it can change a block before it. Only labels tie the text before
/// and after it, which [`Labels`] follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ResumePoint {
  /// The byte where the line starts.
  pub byte: usize,
  /// The byte after the newline that ends the line. The text up to here makes the line a resume point.
  pub line_end: usize,
}

/// The lines of `s` after the line start `from` that can be resume points, as far as heal sees: complete lines in
/// the first column, after a blank line, outside a fence of [`FenceScan`], that start neither a list item nor a
/// quote. The parse keeps those where a block starts at the top level.
///
/// The scan does not know HTML blocks, and it reads a few lines otherwise than pulldown-cmark, as [`FenceScan`]
/// says, so the parse decides. Heal reads the lines as the scan does, so the text before a resume point heals to
/// itself.
fn resume_candidates(s: &str, from: usize) -> Vec<ResumePoint> {
  let mut fences = FenceScan::default();
  let mut after_blank = false;
  let mut points = Vec::new();
  let mut at = from;
  for raw in s[from..].split_inclusive('\n') {
    let line_start = at;
    at += raw.len();
    let line = raw.strip_suffix('\n').unwrap_or(raw);
    let line = line.strip_suffix('\r').unwrap_or(line);
    let in_fence = fences.line(line);
    if !in_fence && after_blank && raw.ends_with('\n') && starts_a_resumable_block(line) {
      points.push(ResumePoint { byte: line_start, line_end: at });
    }
    after_blank = !in_fence && fences.open.is_none() && line.trim().is_empty();
  }
  points
}

/// A line in the first column that starts neither a list item nor a quote, so it cannot continue a
/// block from before a blank line.
fn starts_a_resumable_block(line: &str) -> bool {
  let Some(first) = line.chars().next() else { return false };
  if first.is_whitespace() || first == '>' {
    return false;
  }
  let marker_end = |rest: &str| rest.is_empty() || rest.starts_with([' ', '\t']);
  if let Some(rest) = line.strip_prefix(['-', '*', '+']) {
    return !marker_end(rest);
  }
  let digits = line.len() - line.trim_start_matches(|c: char| c.is_ascii_digit()).len();
  if (1..=9).contains(&digits) {
    if let Some(rest) = line[digits..].strip_prefix(['.', ')']) {
      return !marker_end(rest);
    }
  }
  true
}

/// The label of a link reference definition or of a footnote, as pulldown-cmark matches it: without case, with each
/// run of ASCII whitespace as one space, and without whitespace at its ends. Other whitespace, such as a no-break
/// space, is part of the label.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Label {
  footnote: bool,
  name: UniCase<String>,
}

impl Label {
  fn new(footnote: bool, name: &str) -> Self {
    let words = name.split(is_ascii_whitespace).filter(|word| !word.is_empty());
    Self { footnote, name: UniCase::new(words.collect::<Vec<_>>().join(" ")) }
  }
}

/// What a use of a label gives: the destination and the title of the first link reference definition of the label,
/// or two empty strings for a footnote, whose use needs only a definition.
type Target = (String, String);

/// The uses of footnotes in `s`: each `[^` with its label up to the `]`, or with `None` when the scan cannot read the
/// label, because it has an escape or continues on the next line. Such a use can be a use of any footnote.
///
/// The scan finds each use that pulldown-cmark finds, and more: a `[^` in code, or the label of a definition.
/// A `[^` with a `[` in its label, or with no `]` before the end of the text, is no use.
fn footnote_uses(s: &str) -> impl Iterator<Item = (usize, Option<&str>)> {
  s.match_indices("[^").filter_map(|(at, _)| {
    let rest = &s[at + 2..];
    let end = rest.find([']', '[', '\n', '\\'])?;
    match rest.as_bytes()[end] {
      b']' if end > 0 => Some((at, Some(&rest[..end]))),
      b'\n' | b'\\' => Some((at, None)),
      _ => None,
    }
  })
}

/// What the parse of the text after a resume point notes besides its tokens, at bytes of the whole text.
#[derive(Default)]
struct TailScan {
  /// The bytes where the lines of [`resume_candidates`] start, in order.
  candidates: Vec<usize>,
  /// For each of `candidates`, the number of tokens before it when a block starts there at the top level.
  indices: Vec<Option<usize>>,
  /// The number of open blocks and inlines at the event that the parse is at.
  depth: usize,
  /// The link reference definitions and the footnote definitions, each at its byte, with its target. A link label
  /// has only its first definition.
  definitions: Vec<(usize, Label, Target)>,
  /// The uses of link references and of footnotes, each at its byte, with or without a definition.
  uses: Vec<(usize, Label)>,
  /// The bytes of the uses of footnotes whose label the scan cannot read.
  any_footnote: Vec<usize>,
  /// The reference links and images that a definition expands, each at its byte, with the length of its destination
  /// and title, which counts against the expansion limit of pulldown-cmark.
  expansions: Vec<(usize, usize)>,
}

impl TailScan {
  /// Note `event`, which starts at `at` after `tokens` tokens.
  fn note(&mut self, event: &Event<'_>, at: usize, tokens: usize) {
    // The first event at or after a candidate tells whether a block starts there at the top level. The end of a
    // block starts where the block does, so it comes before each candidate in the block.
    while let Some(&candidate) = self.candidates.get(self.indices.len()) {
      if at < candidate {
        break;
      }
      let starts = self.depth == 0 && at == candidate && matches!(event, Event::Start(_) | Event::Rule);
      self.indices.push(starts.then_some(tokens));
    }
    match event {
      Event::Start(Tag::Link { link_type, id, .. } | Tag::Image { link_type, id, .. })
        if matches!(link_type, LinkType::Reference | LinkType::Collapsed | LinkType::Shortcut) =>
      {
        self.uses.push((at, Label::new(false, id)));
      }
      _ => {}
    }
    match event {
      Event::Start(Tag::Link { link_type, dest_url, title, .. } | Tag::Image { link_type, dest_url, title, .. })
        if !matches!(link_type, LinkType::Inline | LinkType::Autolink | LinkType::Email) =>
      {
        self.expansions.push((at, dest_url.len() + title.len()));
      }
      Event::Start(Tag::FootnoteDefinition(label)) => {
        self.definitions.push((at, Label::new(true, label), Target::default()));
      }
      _ => {}
    }
    match event {
      Event::Start(_) => self.depth += 1,
      Event::End(_) => self.depth -= 1,
      _ => {}
    }
  }

  /// Move each byte by `by`.
  fn shift(&mut self, by: usize) {
    self.candidates.iter_mut().for_each(|at| *at += by);
    self.definitions.iter_mut().for_each(|(at, ..)| *at += by);
    self.uses.iter_mut().for_each(|(at, _)| *at += by);
    self.any_footnote.iter_mut().for_each(|at| *at += by);
    self.expansions.iter_mut().for_each(|(at, _)| *at += by);
  }

  /// The target of the first definition of each label.
  fn targets(&self) -> HashMap<&Label, &Target> {
    let mut targets = HashMap::new();
    let mut definitions: Vec<_> = self.definitions.iter().collect();
    definitions.sort_by_key(|(at, ..)| *at);
    for (_, label, target) in definitions {
      targets.entry(label).or_insert(target);
    }
    targets
  }

  /// Whether a parse that starts again at `point` gives other tokens on either side than a parse of the whole text,
  /// because a footnote ties the two sides: a footnote that a definition before `point` gives to a use after it, and
  /// a footnote use that the scan cannot read on one side, with a footnote definition on the other.
  ///
  /// A link reference definition before `point` is no tie, because the parse from `point` gets it from [`Labels`].
  /// A use before `point` of a label that a definition after it gives is no tie either, as [`Labels`] says.
  fn ties(&self, point: usize) -> bool {
    let footnote_definitions = self.definitions.iter().filter(|(_, label, _)| label.footnote).map(|(at, ..)| *at);
    let defined_before = |label: &Label| self.definitions.iter().any(|(at, other, _)| *at < point && other == label);
    self.uses.iter().any(|(at, label)| *at >= point && label.footnote && defined_before(label))
      || (self.any_footnote.iter().any(|&at| at >= point) && footnote_definitions.clone().any(|at| at < point))
      || (self.any_footnote.iter().any(|&at| at < point) && footnote_definitions.clone().any(|at| at >= point))
  }
}

/// The labels of the text before a resume point, which tie it to the text after it.
///
/// A link reference definition, such as `[a]: https://a.example`, makes each `[a]` in the text a link, also before
/// the definition, and a footnote definition, such as `[^1]: Note`, makes each `[^1]` a footnote. The parse of the
/// text after the resume point gets the link reference definitions before it through the broken-link callback of
/// pulldown-cmark, but it cannot get a footnote definition. So that parse gives the tokens of a parse of the whole
/// text only while the text after the point uses no footnote that the text before defines, gives no label that the
/// text before defines another target, and gives no label that the text before uses another target. A use whose
/// definition comes later keeps the target that the parse of the use saw.
///
/// pulldown-cmark stops expanding reference links once their destinations and titles add up to the length of the
/// text, or 100 KB if more, and a parse of the text after a resume point starts with a full budget. So the labels
/// count the expansions, and the text is parsed whole once they add up to [`EXPANSION_LIMIT`].
#[derive(Clone, Default)]
struct Labels {
  /// The labels that the text defines, each with the target of its first definition.
  defined: HashMap<Label, Target>,
  /// The labels that the text uses and does not define, each with the target that a definition after the resume
  /// point gave it when the text was parsed, or `None` when it had no definition.
  used: HashMap<Label, Option<Target>>,
  /// Whether the text holds a footnote use whose label the scan cannot read.
  any_footnote: bool,
  /// The sum of the lengths of the destinations and the titles of the reference links and images of the text.
  expanded: usize,
}

/// The expansion of reference links that a parse of any text allows, the least limit of pulldown-cmark.
const EXPANSION_LIMIT: usize = 100_000;

impl Labels {
  /// Whether `tail`, the text after the resume point, uses a footnote that the text before defines. The parse of
  /// the tail would then differ, so the caller parses the text whole without a parse of the tail first.
  fn footnote_ties(&self, tail: &str) -> bool {
    let defines_a_footnote = self.defined.keys().any(|label| label.footnote);
    defines_a_footnote
      && footnote_uses(tail)
        .any(|(_, label)| label.is_none_or(|label| self.defined.contains_key(&Label::new(true, label))))
  }

  /// Whether the tokens before the resume point, and the tokens of `tail`, the text after it, are those of a parse
  /// of the whole text: the tail gives each label that the text before uses the target that the parse of that text
  /// saw, and each label that the text before defines its target, and uses no footnote that the text before defines.
  fn hold_with(&self, tail: &TailScan) -> bool {
    let targets = tail.targets();
    let target_of = |label: &Label| targets.get(label).copied();
    targets.iter().all(|(label, target)| {
      self.used.get(*label).is_none_or(|seen| seen.as_ref() == Some(*target))
        && self.defined.get(*label).is_none_or(|defined| defined == *target)
    }) && self.used.iter().all(|(label, seen)| seen.is_none() || target_of(label) == seen.as_ref())
      && !tail.uses.iter().any(|(_, label)| label.footnote && self.defined.contains_key(label))
      && !(self.any_footnote && tail.definitions.iter().any(|(_, label, _)| label.footnote))
      && !(!tail.any_footnote.is_empty() && self.defined.keys().any(|label| label.footnote))
      && self.expanded + tail.expansions.iter().map(|(_, len)| len).sum::<usize>() < EXPANSION_LIMIT
  }

  /// Add the labels of the text of `tail` before `point`, a resume point of the tail.
  fn extend(&mut self, tail: &TailScan, point: usize) {
    let targets = tail.targets();
    for (_, label, target) in tail.definitions.iter().filter(|(at, ..)| *at < point) {
      self.used.remove(label);
      self
        .defined
        .entry(label.clone())
        .or_insert_with(|| targets.get(label).map_or_else(|| target.clone(), |&t| t.clone()));
    }
    for (_, label) in tail.uses.iter().filter(|(at, _)| *at < point) {
      if !self.defined.contains_key(label) {
        self.used.entry(label.clone()).or_insert_with(|| targets.get(label).map(|&target| target.clone()));
      }
    }
    self.any_footnote |= tail.any_footnote.iter().any(|&at| at < point);
    self.expanded += tail.expansions.iter().filter(|(at, _)| *at < point).map(|(_, len)| len).sum::<usize>();
  }
}

/// The tokens of a text after a resume point, its resume points with the index of the first token of each, and what
/// its parse noted.
struct ParsedTail<'s> {
  tokens: Vec<Token<'s>>,
  points: Vec<(ResumePoint, usize)>,
  scan: TailScan,
}

impl ParsedTail<'_> {
  /// The last resume point after `from` where a parse can start again, with the index of its first token in the
  /// tokens of the tail.
  fn last_point(&self, from: usize) -> Option<(ResumePoint, usize)> {
    self.points.iter().rev().find(|(point, _)| point.byte > from && !self.scan.ties(point.byte)).copied()
  }
}

/// The tokens of `s[from..]`, where `from` is 0 or a [`ResumePoint`] of `s`, the resume points after `from`, and what
/// the parse noted. `before` is the tail of the tokens of `s[..from]`, at least its last two tokens, which set the
/// breaks before the first block. `kept` holds the labels of `s[..from]`.
fn parse_tail<'s>(s: &'s str, from: usize, before: &[Token<'s>], kept: &Labels) -> ParsedTail<'s> {
  let candidates = resume_candidates(s, from);
  let mut scan =
    TailScan { candidates: candidates.iter().map(|point| point.byte - from).collect(), ..TailScan::default() };
  let mut tokens = before.to_vec();
  let seed = tokens.len();
  parse_into(&s[from..], &mut tokens, Some((&mut scan, kept)));
  tokens.drain(..seed);
  let points = candidates.into_iter().zip(&scan.indices).filter_map(|(point, index)| Some((point, (*index)? - seed)));
  let points = points.collect();
  for (at, label) in footnote_uses(&s[from..]) {
    match label {
      Some(label) => scan.uses.push((at, Label::new(true, label))),
      None => scan.any_footnote.push(at),
    }
  }
  scan.shift(from);
  ParsedTail { tokens, points, scan }
}

/// A new [`ParseState::generation`]. Generation 0 belongs to the default state, which holds no tokens.
fn next_generation() -> u64 {
  static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
  NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// The owned tokens of a parsed text, with what a parse of the next text needs to start from where
/// this one can.
#[derive(Clone, Default)]
pub(crate) struct ParseState {
  /// The tokens of the text.
  pub tokens: std::sync::Arc<Vec<Token<'static>>>,
  /// A number for this parse, unique in the process. A cache keyed by it knows its tokens are unchanged.
  pub generation: u64,
  /// The generation of the parse this one started from, and how many of its first tokens this one kept.
  /// A cache entry for tokens before that count, valid for that generation, is valid for this one.
  pub kept_from: Option<(u64, usize)>,
  /// The last resume point of the text, the index of its first token, and the text up to the end of
  /// its line. A next text that starts with that text keeps the tokens before the index.
  resume: Option<(ResumePoint, usize, std::sync::Arc<str>)>,
  /// The labels of the text before the resume point.
  labels: Labels,
}

impl ParseState {
  /// Parse `text`. When `previous` was the parse of a text with the same start, keep its tokens up to
  /// its last resume point, and parse only the text from there.
  ///
  /// A streamed reply grows at its end, so most of its text is in the kept tokens, and a frame parses
  /// only the end. The tokens are the same as the tokens of [`parse`]. When a label ties the kept text to the end,
  /// as [`Labels`] says, the text is parsed whole.
  pub(crate) fn parse(text: &str, previous: Option<ParseState>) -> ParseState {
    if let Some(mut previous) = previous {
      if let Some((point, index, prefix)) = previous
        .resume
        .take()
        .filter(|(point, _, prefix)| text.starts_with(&**prefix) && !previous.labels.footnote_ties(&text[point.byte..]))
      {
        let mut tokens = std::sync::Arc::try_unwrap(previous.tokens).unwrap_or_else(|tokens| (*tokens).clone());
        tokens.truncate(index);
        let before = &tokens[index.saturating_sub(2)..];
        let tail = parse_tail(text, point.byte, before, &previous.labels);
        if previous.labels.hold_with(&tail.scan) {
          let mut labels = previous.labels;
          let resume = match tail.last_point(point.byte) {
            Some((next, next_index)) => {
              labels.extend(&tail.scan, next.byte);
              (next, index + next_index, std::sync::Arc::from(&text[..next.line_end]))
            }
            None => (point, index, prefix),
          };
          tokens.extend(crate::types::tokens_to_owned(&tail.tokens));
          return ParseState {
            tokens: std::sync::Arc::new(tokens),
            resume: Some(resume),
            labels,
            generation: next_generation(),
            kept_from: Some((previous.generation, index)),
          };
        }
      }
    }
    let tail = parse_tail(text, 0, &[], &Labels::default());
    let mut labels = Labels::default();
    let resume = tail.last_point(0).map(|(point, index)| {
      labels.extend(&tail.scan, point.byte);
      (point, index, std::sync::Arc::from(&text[..point.line_end]))
    });
    ParseState {
      tokens: std::sync::Arc::new(crate::types::tokens_to_owned(&tail.tokens)),
      resume,
      labels,
      generation: next_generation(),
      kept_from: None,
    }
  }

  /// [`heal`] of `raw`, which heals only the text after the last resume point of this state when `raw`
  /// starts with the text up to that point.
  ///
  /// Heal changes only the text after the last blank line outside a fence, so the text before a resume
  /// point heals to itself.
  pub(crate) fn heal<'r>(&self, raw: &'r str) -> Cow<'r, str> {
    let from = match &self.resume {
      Some((point, _, prefix)) if raw.starts_with(&**prefix) => point.byte,
      _ => return heal(raw),
    };
    match heal(&raw[from..]) {
      Cow::Borrowed(tail) => Cow::Borrowed(&raw[..from + tail.len()]),
      Cow::Owned(tail) => Cow::Owned(format!("{}{tail}", &raw[..from])),
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  thread_local! {
    /// The number of calls of `parse_into` on this thread, which a test sets to 0.
    pub(super) static PARSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
  }

  #[test]
  fn empty() {
    let md = parse("");
    assert!(md.tokens.is_empty());
  }

  #[test]
  fn text() {
    let md = parse("Some text");
    let mut it = md.tokens.iter();
    assert_eq!(it.next().unwrap().text(), "Some text");
    assert!(it.next().is_none());
  }

  /// A tag other than `<img>` and `<br>` shows as written, and `<br/>` breaks the line.
  #[test]
  fn test_html_tags_preserved() {
    let md = parse("This is a <tag>test</tag> with <br/> tags");
    assert!(md.tokens.iter().any(|token| matches!(token, Token::Text { text, .. } if text.contains("<tag>"))));
    assert!(md.tokens.iter().any(|token| matches!(token, Token::Text { text, .. } if text.contains("</tag>"))));
    let with = md.tokens.iter().position(|token| token.text() == " with ").unwrap();
    assert!(
      matches!(&md.tokens[with + 1..=with + 2], [Token::Newline, Token::Text { text, .. }] if text.as_ref() == " tags")
    );
  }

  /// The attributes of an `<img>` tag give the fields of the image, and a size can end with `px`.
  #[test]
  fn an_img_tag_gives_an_image_with_its_alt_title_and_size() {
    let md = parse(r#"Logo <img src="logo.png" alt="The logo" title="Membrane" width="120" height="40px"> here"#);

    let image = md.tokens.iter().find(|token| matches!(token, Token::Image { .. }));

    let Some(Token::Image { alt, url, title, width, height, .. }) = image else {
      panic!("no image in {:?}", md.tokens)
    };
    assert_eq!(
      (alt.as_ref(), url.as_ref(), title.as_deref(), *width, *height),
      ("The logo", "logo.png", Some("Membrane"), Some(120), Some(40))
    );
  }

  /// pulldown-cmark gives each line of an HTML block as an event of its own, and a tag can continue on the
  /// next line.
  #[test]
  fn an_img_tag_that_spans_lines_in_an_html_block_gives_an_image() {
    let md = parse("<div>\n<img\n  src=\"wide.png\"\n  height=\"30\">\n</div>\n");

    let image = md.tokens.iter().find(|token| matches!(token, Token::Image { .. }));

    assert!(
      matches!(image, Some(Token::Image { url, width: None, height: Some(30), .. }) if url.as_ref() == "wide.png"),
      "{:?}",
      md.tokens
    );
  }

  /// An `<img>` tag without a `src` has no image to show, so it shows as written.
  #[test]
  fn an_img_tag_without_src_shows_as_written() {
    let md = parse(r#"a <img alt="x"> b"#);

    assert!(!md.tokens.iter().any(|token| matches!(token, Token::Image { .. })), "{:?}", md.tokens);
    assert!(md.tokens.iter().any(|token| token.text() == r#"<img alt="x">"#), "{:?}", md.tokens);
  }

  /// HTML writes `&` in an attribute as `&amp;`, so the URL of the image holds a plain `&`.
  #[test]
  fn an_amp_entity_in_src_gives_an_ampersand() {
    let md = parse(r#"<img src="https://example.com/a.png?w=1&amp;h=2">"#);

    assert!(
      matches!(md.tokens.as_slice(), [Token::Image { url, .. }] if url.as_ref() == "https://example.com/a.png?w=1&h=2"),
      "{:?}",
      md.tokens
    );
  }

  /// A `<br>` tag in a table cell breaks the line, and an `<img>` tag and a markdown image show as images.
  #[test]
  fn br_img_and_markdown_images_in_a_table_cell_give_tokens() {
    let md = parse("| a |\n|---|\n| x<br>y <img src=\"i.png\" width=16> ![m](m.png) |\n");

    let Some(Token::Table(table)) = md.tokens.first() else { panic!("no table in {:?}", md.tokens) };
    let cell: Vec<String> = table.rows[0][0]
      .iter()
      .map(|token| match token {
        Token::Newline => "\n".to_owned(),
        Token::Image { url, .. } => format!("image {url}"),
        token => token.text().to_owned(),
      })
      .collect();

    assert_eq!(cell, ["x", "\n", "y ", "image i.png", " ", "image m.png"]);
  }

  #[test]
  fn test_empty_list_items() {
    let md = parse("- \n- Item with content\n- ");
    let mut it = md.tokens.iter();
    let first_marker = it.next().unwrap();
    assert!(first_marker.is_list_marker());
    if let Token::ListMarker { marker, indent_level } = first_marker {
      assert_eq!(marker.as_ref(), "• ");
      assert_eq!(*indent_level, 1);
    }
  }

  #[test]
  fn test_headers_in_list_items() {
    let md = parse("- # Heading in list\n  Some text under heading");
    let tokens: Vec<_> = md.tokens.iter().collect();
    assert!(tokens.iter().any(|t| matches!(t, Token::ListMarker { .. })));
    assert!(tokens.iter().any(|t| matches!(t, Token::Text { style, .. } if style.heading.is_some())));
  }

  #[test]
  fn test_nested_lists() {
    let md = parse("- Item 1\n  - Nested item\n- Item 2");
    let markers: Vec<_> = md.tokens.iter().filter(|t| t.is_list_marker()).collect();
    assert_eq!(markers.len(), 3);
    if let Token::ListMarker { indent_level, .. } = markers[1] {
      assert_eq!(*indent_level, 2);
    }
  }

  #[test]
  fn soft_break() {
    let md = parse("Line 1\nLine 2");
    let mut it = md.tokens.iter();
    assert_eq!(it.next().unwrap().text(), "Line 1");
    // A soft break becomes a space, as CommonMark specifies.
    assert_eq!(it.next().unwrap().text(), " ");
    assert_eq!(it.next().unwrap().text(), "Line 2");
    assert!(it.next().is_none());
  }

  #[test]
  fn hard_break() {
    // Two spaces before a newline give a hard break.
    let md = parse("Line 1  \nLine 2");
    let mut it = md.tokens.iter();
    assert_eq!(it.next().unwrap().text(), "Line 1");
    assert!(it.next().unwrap().is_newline());
    assert_eq!(it.next().unwrap().text(), "Line 2");
    assert!(it.next().is_none());
  }

  #[test]
  fn bold() {
    let md = parse("**bold**");
    let mut it = md.tokens.iter();
    let token = it.next().unwrap();
    assert_eq!(token.text(), "bold");
    if let Token::Text { style, .. } = token {
      assert!(style.bold);
    }
  }

  #[test]
  fn italic() {
    let md = parse("*italic*");
    let mut it = md.tokens.iter();
    let token = it.next().unwrap();
    assert_eq!(token.text(), "italic");
    if let Token::Text { style, .. } = token {
      assert!(style.italic);
    }
  }

  #[test]
  fn inline_code() {
    let md = parse("`code`");
    let mut it = md.tokens.iter();
    let token = it.next().unwrap();
    assert_eq!(token.text(), "code");
    if let Token::Text { style, .. } = token {
      assert!(style.inline_code);
    }
  }

  #[test]
  fn heading() {
    let md = parse("# Heading");
    let mut it = md.tokens.iter();
    let token = it.next().unwrap();
    assert_eq!(token.text(), "Heading");
    if let Token::Text { style, .. } = token {
      assert_eq!(style.heading, Some(1));
    }
  }

  #[test]
  fn heading_levels() {
    for level in 1..=6u8 {
      let input = format!("{} H{level}", "#".repeat(level as usize));
      let md = parse(&input);
      let token = md.tokens.iter().find(|t| matches!(t, Token::Text { style, .. } if style.heading.is_some()));
      assert!(token.is_some(), "Expected heading token for H{level}");
      if let Some(Token::Text { style, .. }) = token {
        assert_eq!(style.heading, Some(level), "Wrong level for H{level}");
      }
    }
  }

  #[test]
  fn code_block() {
    let md = parse("```rust\nlet x = 1;\n```");
    let mut it = md.tokens.iter();
    let token = it.next().unwrap();
    if let Token::CodeBlock { text, language } = token {
      assert_eq!(text.as_ref(), "let x = 1;");
      assert_eq!(language.as_deref(), Some("rust"));
    } else {
      panic!("Expected CodeBlock");
    }
  }

  #[test]
  fn link() {
    let md = parse("[click](https://example.com)");
    let mut it = md.tokens.iter();
    let token = it.next().unwrap();
    assert_eq!(token.text(), "click");
    assert_eq!(token.href(), Some("https://example.com"));
  }

  #[test]
  fn ordered_list() {
    let md = parse("1. First\n2. Second\n3. Third");
    let markers: Vec<_> = md.tokens.iter().filter(|t| t.is_list_marker()).collect();
    assert_eq!(markers.len(), 3);
    if let Token::ListMarker { marker, .. } = markers[0] {
      assert_eq!(marker.as_ref(), "1. ");
    }
    if let Token::ListMarker { marker, .. } = markers[1] {
      assert_eq!(marker.as_ref(), "2. ");
    }
  }

  /// The markers with text of `md`.
  fn markers(md: &str) -> Vec<String> {
    let tokens = parse(md).tokens;
    tokens.iter().filter(|t| t.is_list_marker() && !t.text().is_empty()).map(|t| t.text().to_owned()).collect()
  }

  /// An ordered list keeps the delimiter of its source, `.` or `)`, as on GitHub.
  #[test]
  fn an_ordered_list_keeps_its_delimiter() {
    assert_eq!(markers("1) One\n2) Two\n"), ["1) ", "2) "]);
    assert_eq!(markers("7) Seven\n\n8) Eight\n"), ["7) ", "8) "]);
    assert_eq!(markers("> 1) In a quote\n"), ["1) "]);
    assert_eq!(markers("- Outer\n  1) Inner\n  2) Inner\n- Outer\n"), ["• ", "1) ", "2) ", "• "]);
    assert_eq!(markers("1. Dot\n\n1) Paren\n"), ["1. ", "1) "]);
  }

  #[test]
  fn strikethrough() {
    let md = parse("~~struck~~");
    let mut it = md.tokens.iter();
    let token = it.next().unwrap();
    assert_eq!(token.text(), "struck");
    if let Token::Text { style, .. } = token {
      assert!(style.strikethrough);
    }
  }

  #[test]
  fn horizontal_rule() {
    let md = parse("above\n\n---\n\nbelow");
    assert!(md.tokens.iter().any(|t| matches!(t, Token::HorizontalRule)));
  }

  #[test]
  fn blockquote() {
    let md = parse("> quoted text");
    let tokens: Vec<_> = md.tokens.iter().collect();
    assert!(tokens.iter().any(|t| matches!(t, Token::BlockquoteStart)));
    assert!(tokens.iter().any(|t| matches!(t, Token::BlockquoteEnd)));
    assert!(tokens.iter().any(|t| matches!(t, Token::Text { text, .. } if text.as_ref() == "quoted text")));
  }

  #[test]
  fn task_list() {
    let md = parse("- [x] Done\n- [ ] Not done");
    let task_markers: Vec<_> = md.tokens.iter().filter(|t| matches!(t, Token::TaskListMarker { .. })).collect();
    assert_eq!(task_markers.len(), 2);
    if let Token::TaskListMarker { checked, .. } = task_markers[0] {
      assert!(*checked);
    }
    if let Token::TaskListMarker { checked, .. } = task_markers[1] {
      assert!(!*checked);
    }
  }

  #[test]
  fn table() {
    let md = parse("| A | B |\n|---|---|\n| 1 | 2 |\n| 3 | 4 |");
    let table = md.tokens.iter().find(|t| matches!(t, Token::Table(_)));
    assert!(table.is_some());
    if let Some(Token::Table(data)) = table {
      assert_eq!(data.headers.len(), 2);
      assert_eq!(data.rows.len(), 2);
      assert_eq!(data.rows[0].len(), 2);
    }
  }

  #[test]
  fn image() {
    let md = parse("![alt text](https://example.com/image.png)");
    let img = md.tokens.iter().find(|t| matches!(t, Token::Image { .. }));
    assert!(img.is_some());
    if let Some(Token::Image { alt, url, .. }) = img {
      assert_eq!(alt.as_ref(), "alt text");
      assert_eq!(url.as_ref(), "https://example.com/image.png");
    }
  }

  #[test]
  fn mixed_bold_italic() {
    let md = parse("***bold italic***");
    let mut it = md.tokens.iter();
    let token = it.next().unwrap();
    if let Token::Text { style, .. } = token {
      assert!(style.bold);
      assert!(style.italic);
    }
  }

  #[test]
  fn unicode() {
    let md = parse("Hello 🌍 world");
    let token = md.tokens.first().unwrap();
    assert_eq!(token.text(), "Hello 🌍 world");
  }

  #[test]
  fn nested_formatting() {
    let md = parse("**bold *and italic* text**");
    let tokens: Vec<_> = md.tokens.iter().collect();
    assert!(tokens.iter().any(|t| matches!(t, Token::Text { style, .. } if style.bold && !style.italic)));
    assert!(tokens.iter().any(|t| matches!(t, Token::Text { style, .. } if style.bold && style.italic)));
  }

  #[test]
  fn empty_link() {
    let md = parse("[](https://example.com)");
    let link = md.tokens.iter().find(|t| matches!(t, Token::Link { .. }));
    assert!(link.is_some());
  }

  #[test]
  fn multi_level_list() {
    let md = parse("- Level 1\n  - Level 2\n    - Level 3");
    let markers: Vec<_> = md
      .tokens
      .iter()
      .filter_map(|t| if let Token::ListMarker { indent_level, .. } = t { Some(*indent_level) } else { None })
      .collect();
    assert_eq!(markers, vec![1, 2, 3]);
  }

  #[test]
  fn paragraphs_separated() {
    let md = parse("Para 1\n\nPara 2");
    let newlines = md.tokens.iter().filter(|t| t.is_newline()).count();
    assert!(newlines >= 2);
  }

  #[test]
  fn code_block_no_language() {
    let md = parse("```\ncode\n```");
    if let Some(Token::CodeBlock { language, .. }) = md.tokens.first() {
      assert!(language.is_none());
    }
  }

  /// The code blocks of `md`, as their text and language.
  fn code_blocks(md: &str) -> Vec<(String, Option<String>)> {
    parse(md)
      .tokens
      .iter()
      .filter_map(|t| match t {
        Token::CodeBlock { text, language } => Some((text.to_string(), language.as_deref().map(str::to_owned))),
        _ => None,
      })
      .collect()
  }

  /// The language of a code block is the first word of its info string, as on GitHub, and a comma also ends it, as
  /// in the `rust,ignore` of rustdoc. The words after it are attributes, not a language.
  #[test]
  fn the_language_of_a_code_block_is_the_first_word_of_its_info_string() {
    let language = |md: &str| code_blocks(md).into_iter().map(|(_, language)| language).collect::<Vec<_>>();
    let rust = vec![Some("rust".to_owned())];
    assert_eq!(language("```rust\nx\n```"), rust);
    assert_eq!(language("```rust ignore\nx\n```"), rust);
    assert_eq!(language("```rust,ignore\nx\n```"), rust);
    assert_eq!(language("```rust, ignore\nx\n```"), rust);
    assert_eq!(language("```  rust  title=\"a b\"\nx\n```"), rust);
    assert_eq!(language("~~~rust\tignore\nx\n~~~"), rust);
    assert_eq!(language("```rust ignore\n```"), rust);
    assert_eq!(language("- ```rust ignore\n  x\n  ```"), rust);
    assert_eq!(language("```c++ x\nx\n```"), vec![Some("c++".to_owned())]);
    assert_eq!(language("```\nx\n```"), vec![None]);
    assert_eq!(language("```,ignore\nx\n```"), vec![None]);
    // CommonMark's whitespace is ASCII, so a no-break space is part of the word.
    assert_eq!(language("```rust\u{a0}x y\nx\n```"), vec![Some("rust\u{a0}x".to_owned())]);
    assert_eq!(language("```rust\u{b}ignore\nx\n```"), rust);
  }

  /// pulldown-cmark gives no text for a fence with no lines, so the end of the block gives its token.
  #[test]
  fn an_empty_fence_is_an_empty_code_block() {
    let empty = |language: Option<&str>| vec![(String::new(), language.map(str::to_owned))];
    assert_eq!(code_blocks("```\n```"), empty(None));
    assert_eq!(code_blocks("```py\n```"), empty(Some("py")));
    assert_eq!(code_blocks("~~~py\n~~~"), empty(Some("py")));
    assert_eq!(code_blocks("```\n\n```"), empty(None));
    assert_eq!(code_blocks("```py\n\n\n```"), empty(Some("py")));
    // An open fence runs to the end of the text.
    assert_eq!(code_blocks("```py"), empty(Some("py")));
    assert_eq!(code_blocks("Intro\n\n```py\n"), empty(Some("py")));
    assert_eq!(code_blocks("Text before.\n\n```\n```\n\nText after."), empty(None));
  }

  #[test]
  fn a_code_block_with_text_is_one_token() {
    assert_eq!(code_blocks("```py\na\n\nb\n\n```"), vec![("a\n\nb".to_owned(), Some("py".to_owned()))]);
    assert_eq!(code_blocks("    indented\n"), vec![("indented".to_owned(), None)]);
  }

  /// An empty code block has the tokens around it of a code block with one line, in a list item, where the
  /// block starts its own row after an empty marker, and in a blockquote.
  #[test]
  fn an_empty_code_block_has_the_tokens_of_a_one_line_block() {
    for (empty, one_line) in [
      ("- item\n\n  ```py\n  ```\n- next", "- item\n\n  ```py\n  x\n  ```\n- next"),
      ("- item\n  ```\n  ```", "- item\n  ```\n  x\n  ```"),
      ("> ```\n> ```", "> ```\n> x\n> ```"),
      ("> Quote.\n>\n> ```\n> ```\n\nAfter.", "> Quote.\n>\n> ```\n> x\n> ```\n\nAfter."),
    ] {
      let (empty_md, one_line_md) = (parse(empty), parse(one_line));
      fn kinds<'s>(tokens: &[Token<'s>]) -> Vec<std::mem::Discriminant<Token<'s>>> {
        tokens.iter().map(std::mem::discriminant).collect()
      }
      assert_eq!(
        kinds(&empty_md.tokens),
        kinds(&one_line_md.tokens),
        "{:?}\n{:?}",
        empty_md.tokens,
        one_line_md.tokens
      );
      assert_eq!(code_blocks(empty), vec![(String::new(), code_blocks(one_line)[0].1.clone())], "{empty:?}");
    }
  }

  #[test]
  fn link_with_code_text() {
    let md = parse("[`code`](https://example.com)");
    let link = md.tokens.iter().find(|t| matches!(t, Token::Link { .. }));
    assert!(link.is_some());
    if let Some(Token::Link { text, href, .. }) = link {
      assert_eq!(text.as_ref(), "code");
      assert_eq!(href.as_ref(), "https://example.com");
    }
  }

  #[test]
  fn nested_blockquotes() {
    let md = parse("> outer\n> > inner");
    let starts = md.tokens.iter().filter(|t| matches!(t, Token::BlockquoteStart)).count();
    assert!(starts >= 2);
  }

  #[test]
  fn table_with_alignment() {
    let md = parse("| Left | Center | Right |\n|:-----|:------:|------:|\n| a | b | c |");
    if let Some(Token::Table(data)) = md.tokens.iter().find(|t| matches!(t, Token::Table(_))) {
      assert_eq!(data.alignments, vec![Alignment::Left, Alignment::Center, Alignment::Right]);
    }
  }

  #[test]
  fn strikethrough_in_bold() {
    let md = parse("**~~struck bold~~**");
    let token = md.tokens.iter().find(|t| matches!(t, Token::Text { style, .. } if style.strikethrough));
    assert!(token.is_some());
    if let Some(Token::Text { style, .. }) = token {
      assert!(style.bold);
      assert!(style.strikethrough);
    }
  }

  #[test]
  fn no_panic_on_malformed() {
    // These should not panic.
    parse("**unclosed bold");
    parse("```unclosed code block");
    parse("[broken link](");
    parse("| broken | table\n|");
    parse("> > > deeply nested");
    parse("- [ unclosed task");
    parse("[^broken footnote");
    parse("");
    parse("   ");
    parse("\n\n\n");
  }

  #[test]
  fn heal_no_fences() {
    assert!(matches!(super::heal("hello world"), std::borrow::Cow::Borrowed(_)));
  }

  #[test]
  fn heal_closed_fence() {
    let input = "```rust\nlet x = 1;\n```";
    assert!(matches!(super::heal(input), std::borrow::Cow::Borrowed(_)));
  }

  #[test]
  fn heal_unclosed_fence() {
    let input = "```rust\nlet x = 1;";
    let healed = super::heal(input);
    assert!(matches!(healed, std::borrow::Cow::Owned(_)));
    assert!(healed.ends_with("```"));
    let md = parse(&healed);
    assert!(md.tokens.iter().any(|t| matches!(t, Token::CodeBlock { .. })));
  }

  #[test]
  fn heal_multiple_fences() {
    let input = "```\nfirst\n```\n\n```python\nprint('hi')";
    let healed = super::heal(input);
    assert!(healed.ends_with("```"));
  }

  #[test]
  fn heal_trailing_newline() {
    let input = "```\ncode\n";
    let healed = super::heal(input);
    assert!(healed.ends_with("\n```"));
    assert!(!healed.ends_with("\n\n```"));
  }

  /// Heal closes a fence with the indent of its opening line, so the closing fence is in the same list item.
  #[test]
  fn heal_closes_a_fence_in_a_list_item_with_its_indent() {
    assert_eq!(super::heal("Intro\n\n- Step:\n\n  ```bash\n  npm"), "Intro\n\n- Step:\n\n  ```bash\n  npm\n  ```");
    assert_eq!(super::heal("1. Step:\n   ```bash\n   npm\n"), "1. Step:\n   ```bash\n   npm\n   ```");
    assert_eq!(super::heal("- a\n  - b\n\n    ```\n    x"), "- a\n  - b\n\n    ```\n    x\n    ```");
    assert_eq!(super::heal("10. Step:\n\n    ~~~~py\n    x"), "10. Step:\n\n    ~~~~py\n    x\n    ~~~~");
    assert_eq!(super::heal("- Step:\n\n\t```\n\tx"), "- Step:\n\n\t```\n\tx\n\t```");
    assert_eq!(super::heal("- Step:\n\n ```\n x"), "- Step:\n\n ```\n x\n ```");
  }

  /// A fence can start on the line of its list marker. Heal closes it with spaces in place of the marker.
  #[test]
  fn heal_closes_a_fence_on_the_line_of_a_list_marker() {
    assert_eq!(super::heal("- ```bash\n  npm"), "- ```bash\n  npm\n  ```");
    assert_eq!(super::heal("10. ~~~\n    x"), "10. ~~~\n    x\n    ~~~");
    assert_eq!(super::heal("- a\n  - ```\n    x"), "- a\n  - ```\n    x\n    ```");
    let done = "- ```bash\n  npm i\n  ```\n\nDone.";
    assert!(matches!(super::heal(done), Cow::Borrowed(_)), "{:?}", super::heal(done));
    assert_eq!(super::heal("1. ```\n   x\n   ```\n\n**b"), "1. ```\n   x\n   ```\n\n**b**");
  }

  /// A run of backticks indented 4 or more spaces past its container is a line of an indented code block, not a
  /// fence, so heal appends no closing fence.
  #[test]
  fn heal_sees_no_fence_in_an_indented_code_block() {
    let done = "Example:\n\n    ```\n    code\n\nMore text.";
    assert!(matches!(super::heal(done), Cow::Borrowed(_)), "{:?}", super::heal(done));
    // The inline heal still closes the run as inline code.
    let prefixes = done.char_indices().map(|(at, _)| &done[..at]).skip(1);
    for md in prefixes.chain(["- a\n\n      ```\n      x", "-     ```\n      x"]) {
      let healed = super::heal(md);
      assert!(healed.get(md.len()..).is_none_or(|added| !added.contains("```")), "{healed:?}");
    }
    // A run in a nested list item is a fence.
    assert_eq!(super::heal("- a\n  - b\n\n    ```\n    x"), "- a\n  - b\n\n    ```\n    x\n    ```");
  }

  /// At each prefix of a reply with a fence in a list item, the healed text has the one code block of the reply
  /// once the fence opens, and no code block before.
  #[test]
  fn heal_of_each_prefix_of_a_fence_in_a_list_item_has_one_code_block() {
    for reply in [
      "Intro\n\n- Step:\n\n  ```bash\n  npm i\n  ```\n\nDone.",
      "Intro\n\n1. Step:\n   ```bash\n   npm i\n   ```\n\nDone.",
      "Intro\n\n- Outer:\n  - Inner:\n\n    ```bash\n    npm i\n    ```\n\nDone.",
      "Intro\n\n10. Step:\n\n    ```bash\n    npm i\n    ```\n\nDone.",
      "Intro\n\n- Step:\n\n  ~~~~py\n  x = 1\n  ~~~~\n\nDone.",
      "Intro\n\n- Step:\n\n ```bash\n npm i\n ```\n\nDone.",
      "Intro\n\n- Step:\n\n   ```bash\n   npm i\n   ```\n\nDone.",
      "Intro\n\n- Step:\n\n\t```bash\n\tnpm i\n\t```\n\nDone.",
      "Intro\n\n- ```bash\n  npm i\n  ```\n\nDone.",
      "Intro\n\n10. ```bash\n    npm i\n    ```\n\nDone.",
    ] {
      let opened = reply.find(['`', '~']).unwrap() + 3;
      let ends = reply.char_indices().map(|(at, _)| at).skip(1).chain([reply.len()]);
      for end in ends {
        let healed = super::heal(&reply[..end]);
        let blocks = parse(&healed).tokens.iter().filter(|token| matches!(token, Token::CodeBlock { .. })).count();
        assert_eq!(blocks, usize::from(end >= opened), "{healed:?}");
      }
    }
  }

  /// Replies with a fence that ends with no closing fence, at a line indented less than its list item, and a reply
  /// with a run indented 4 columns in a fence, which is code.
  const FENCE_ENDS: [&str; 4] = [
    "- a\n  ```\n  x\nDone.\n\nMore.",
    "- a\n  ```\n  x\n- b\n  ```\n  y\n  ```\n\nDone.",
    "- a\n  ```\n  x\n\n```\nTop\n```\n\nEnd.",
    "```\nx\n    ```\ny\n```\n",
  ];

  /// The code blocks that pulldown-cmark finds in `md`, each with the number of lists and of quotes it is in, and
  /// its text.
  fn code_blocks_in_containers(md: &str) -> Vec<(usize, usize, String)> {
    let mut blocks = Vec::new();
    let (mut lists, mut quotes) = (0, 0);
    let mut code: Option<String> = None;
    let options =
      Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES | Options::ENABLE_FOOTNOTES | Options::ENABLE_TASKLISTS;
    for event in Parser::new_ext(md, options) {
      match event {
        Event::Start(Tag::List(_)) => lists += 1,
        Event::End(TagEnd::List(_)) => lists -= 1,
        Event::Start(Tag::BlockQuote(_)) => quotes += 1,
        Event::End(TagEnd::BlockQuote(_)) => quotes -= 1,
        Event::Start(Tag::CodeBlock(_)) => code = Some(String::new()),
        Event::Text(text) => code.iter_mut().for_each(|code| code.push_str(&text)),
        Event::End(TagEnd::CodeBlock) => blocks.push((lists, quotes, code.take().unwrap().trim_end().to_owned())),
        _ => {}
      }
    }
    blocks
  }

  /// At each prefix of a reply, the healed text has the code blocks that pulldown-cmark finds in the prefix, in the
  /// same lists and quotes, where the end of the text closes an open fence. Heal adds no closing fence to a fence
  /// that has ended, so heal of the complete reply changes nothing.
  #[test]
  fn heal_of_each_prefix_has_the_code_blocks_of_the_prefix() {
    for reply in FENCE_ENDS.into_iter().chain(QUOTE_FENCES) {
      let ends = reply.char_indices().map(|(at, _)| at).skip(1).chain([reply.len()]);
      for end in ends {
        let prefix = &reply[..end];
        let healed = super::heal(prefix);
        assert_eq!(
          code_blocks_in_containers(&healed),
          code_blocks_in_containers(prefix),
          "{prefix:?} heals to {healed:?}"
        );
      }
      assert!(matches!(super::heal(reply), Cow::Borrowed(healed) if healed == reply), "{:?}", super::heal(reply));
    }
  }

  /// Heal closes a fence in a quote with the markers of its opening line, so the closing fence is in the same
  /// quote, and in the same list item. The inline heal adds nothing to the code.
  #[test]
  fn heal_closes_a_fence_in_a_quote_with_its_markers() {
    assert_eq!(super::heal("> ```rust"), "> ```rust\n> ```");
    assert_eq!(super::heal("> ```rust\n> let x"), "> ```rust\n> let x\n> ```");
    assert_eq!(super::heal(">```\n>x"), ">```\n>x\n>```");
    assert_eq!(super::heal("> > ```\n> > x"), "> > ```\n> > x\n> > ```");
    assert_eq!(super::heal("> Text\nlazy\n> ```\n> x"), "> Text\nlazy\n> ```\n> x\n> ```");
    assert_eq!(super::heal("> - ```\n>   x"), "> - ```\n>   x\n>   ```");
    assert_eq!(super::heal("> - a\n>\n>   ```\n>   x"), "> - a\n>\n>   ```\n>   x\n>   ```");
    assert_eq!(super::heal("- > ```\n  > x"), "- > ```\n  > x\n  > ```");
    // A closed fence, and a fence that a line without its quote markers ends, need no closer.
    for done in ["> ```rust\n> x\n> ```", "> ```\n> x\nAfter", "> > ```\n> x", "> ```\n> x\n\nAfter"] {
      assert!(matches!(super::heal(done), Cow::Borrowed(healed) if healed == done), "{:?}", super::heal(done));
    }
  }

  /// Replies with fences in quotes: nested quotes, a quote after a lazy line, a list item in a quote and a quote in a
  /// list item, and fences that a line with fewer quote markers ends.
  const QUOTE_FENCES: [&str; 8] = [
    "Intro\n\n> ```rust\n> let x = 1;\n> ```\n\nDone.",
    ">```\n>x\n>```\n",
    "> > ```\n> > x\n> > ```\n> after\n\nDone.",
    "> Text\nlazy\n> ```\n> x\n> ```\n\nDone.",
    "> - Step:\n>\n>   ```bash\n>   npm i\n>   ```\n\nDone.",
    "- Step:\n\n  > ```\n  > x\n  > ```\n\nDone.",
    "> ```\n> x\nNot code.\n\n```\nTop\n```\n",
    "> > ```\n> x\n\nDone.",
  ];

  #[test]
  fn heal_unclosed_bold() {
    let healed = super::heal("**bold text");
    assert_eq!(&*healed, "**bold text**");
    let md = parse(&healed);
    assert!(md.tokens.iter().any(|t| matches!(t, Token::Text { style, .. } if style.bold)));
  }

  #[test]
  fn heal_unclosed_italic() {
    let healed = super::heal("*italic text");
    assert_eq!(&*healed, "*italic text*");
    let md = parse(&healed);
    assert!(md.tokens.iter().any(|t| matches!(t, Token::Text { style, .. } if style.italic)));
  }

  #[test]
  fn heal_unclosed_strikethrough() {
    let healed = super::heal("~~struck");
    assert_eq!(&*healed, "~~struck~~");
    let md = parse(&healed);
    assert!(md.tokens.iter().any(|t| matches!(t, Token::Text { style, .. } if style.strikethrough)));
  }

  #[test]
  fn heal_unclosed_inline_code() {
    let healed = super::heal("`code");
    assert_eq!(&*healed, "`code`");
    let md = parse(&healed);
    assert!(md.tokens.iter().any(|t| matches!(t, Token::Text { style, .. } if style.inline_code)));
  }

  #[test]
  fn heal_unclosed_link_text() {
    let healed = super::heal("[link text");
    assert_eq!(&*healed, "[link text]()");
    let md = parse(&healed);
    assert!(md.tokens.iter().any(|t| matches!(t, Token::Link { .. })));
  }

  #[test]
  fn heal_unclosed_link_url() {
    let healed = super::heal("[text](https://example.com");
    assert_eq!(&*healed, "[text]()");
    let md = parse(&healed);
    if let Some(Token::Link { text, href, .. }) = md.tokens.iter().find(|t| matches!(t, Token::Link { .. })) {
      assert_eq!(text.as_ref(), "text");
      assert_eq!(href.as_ref(), "");
    } else {
      panic!("Expected Link token");
    }
  }

  #[test]
  fn heal_removes_a_partial_url() {
    assert_eq!(super::heal("See [app](program:/my"), "See [app]()");
    assert_eq!(super::heal("See [app]("), "See [app]()");
    assert_eq!(super::heal("[r](github:repos.one(owner:\"a\""), "[r]()");
    assert_eq!(super::heal("**See [app](program:/my"), "**See [app]()**");
    assert_eq!(super::heal("[a](x`y"), "[a]()");
    assert_eq!(super::heal("line\n[a](x"), "line\n[a]()");
  }

  #[test]
  fn heal_removes_a_trailing_marker_run() {
    assert_eq!(super::heal("Done.\n\n**"), "Done.\n\n");
    assert_eq!(super::heal("**Summary*"), "**Summary**");
    assert_eq!(super::heal("See [app]"), "See [app]()");
    assert_eq!(super::heal("See ["), "See ");
    assert_eq!(super::heal("my_"), "my");
    assert_eq!(super::heal("end\\"), "end");
  }

  #[test]
  fn heal_keeps_a_closed_construct_at_the_end() {
    for input in ["**bold**", "_it_", "`code`", "~~s~~", "***both***", "```\ncode\n```", "~~~\ncode\n~~~"] {
      assert_eq!(super::heal(input), input);
    }
  }

  #[test]
  fn heal_removes_an_incomplete_block_marker_line() {
    assert_eq!(super::heal("Intro line\n-"), "Intro line\n");
    assert_eq!(super::heal("Intro\n\n---"), "Intro\n\n");
    assert_eq!(super::heal("Intro\n\n---\n"), "Intro\n\n---\n");
    assert_eq!(super::heal("- a\n- "), "- a\n");
    assert_eq!(super::heal("Intro\n1."), "Intro\n");
    assert_eq!(super::heal("Title\n==="), "Title\n");
    assert_eq!(super::heal("Intro\n\n##"), "Intro\n\n");
    assert_eq!(super::heal("Intro\n\n> "), "Intro\n\n");
    assert_eq!(super::heal("- [ ]"), "");
    assert_eq!(super::heal("- a\n  - "), "- a\n");
  }

  #[test]
  fn heal_keeps_a_line_with_content() {
    for input in ["- a", "1. a", "# Title", "> quote", "- [ ] task", "    - ", "a - b"] {
      assert!(matches!(super::heal(input), std::borrow::Cow::Borrowed(_)), "{input:?}");
    }
  }

  #[test]
  fn heal_closed_constructs_no_change() {
    let input = "**bold** and *italic* and `code` and [link](url)";
    assert!(matches!(super::heal(input), std::borrow::Cow::Borrowed(_)));
  }

  #[test]
  fn heal_inline_inside_code_fence_ignored() {
    // Inline markers inside a closed code block should not trigger healing.
    let input = "```\n**not bold\n```\n\nRegular text";
    assert!(matches!(super::heal(input), std::borrow::Cow::Borrowed(_)));
  }

  #[test]
  fn heal_bold_after_code_block() {
    let input = "```\ncode\n```\n\n**bold text";
    let healed = super::heal(input);
    assert!(healed.ends_with("**"));
  }

  #[test]
  fn heal_table_header_gets_separator() {
    let input = "| A | B | C |\n";
    let healed = super::heal(input);
    assert_eq!(healed, "| A | B | C |\n|---|---|---|");
    let md = parse(&healed);
    assert!(md.tokens.iter().any(|t| matches!(t, Token::Table(_))));
  }

  #[test]
  fn heal_removes_an_incomplete_table_line_above_the_separator() {
    assert_eq!(super::heal("Intro\n\n|"), "Intro\n\n");
    assert_eq!(super::heal("Intro\n\n| A | B |"), "Intro\n\n");
    assert_eq!(super::heal("| A | B |\n|"), "| A | B |\n|---|---|");
    assert_eq!(super::heal("| A | B |\n|---|-"), "| A | B |\n|---|---|");
  }

  #[test]
  fn heal_removes_a_body_row_that_holds_only_its_first_pipe() {
    assert_eq!(super::heal("| A | B |\n|---|---|\n|"), "| A | B |\n|---|---|\n");
    let input = "| A | B |\n|---|---|\n| 1";
    assert!(matches!(super::heal(input), std::borrow::Cow::Borrowed(_)));
  }

  #[test]
  fn heal_table_partial_separator() {
    let input = "| A | B | C |\n|:--";
    let healed = super::heal(input);
    // Should complete the separator to have 3 columns.
    let md = parse(&healed);
    assert!(md.tokens.iter().any(|t| matches!(t, Token::Table(_))), "Expected table, got tokens: {:?}", md.tokens);
  }

  #[test]
  fn heal_table_complete_separator_no_change() {
    let input = "| A | B |\n|---|---|";
    let healed = super::heal(input);
    let md = parse(&healed);
    assert!(md.tokens.iter().any(|t| matches!(t, Token::Table(_))));
  }

  #[test]
  fn heal_table_body_row_no_extra_separator() {
    let input = "| A | B |\n|---|---|\n| 1 | 2 |";
    // Body row in recognized table, no healing needed.
    assert!(matches!(super::heal(input), std::borrow::Cow::Borrowed(_)));
  }

  #[test]
  fn heal_table_partial_separator_ends_with_pipe() {
    let input = "| A | B | C |\n|---|";
    let healed = super::heal(input);
    let md = parse(&healed);
    assert!(md.tokens.iter().any(|t| matches!(t, Token::Table(_))), "Expected table, got: {healed}");
  }

  #[test]
  fn heal_not_a_table() {
    let input = "some text | with a pipe";
    assert!(matches!(super::heal(input), std::borrow::Cow::Borrowed(_)));
  }

  #[test]
  fn heal_tilde_fence() {
    let input = "~~~python\nprint('hi')";
    let healed = super::heal(input);
    assert!(healed.ends_with("\n~~~"));
    let md = parse(&healed);
    assert!(md.tokens.iter().any(|t| matches!(t, Token::CodeBlock { .. })));
  }

  #[test]
  fn heal_tilde_fence_closed() {
    let input = "~~~\ncode\n~~~";
    assert!(matches!(super::heal(input), std::borrow::Cow::Borrowed(_)));
  }

  #[test]
  fn heal_backslash_escape_star() {
    // `\*` is an escaped asterisk, so it opens no italic.
    let input = "\\*not italic";
    assert!(matches!(super::heal(input), std::borrow::Cow::Borrowed(_)));
  }

  #[test]
  fn heal_backslash_escape_bracket() {
    let input = "\\[not a link";
    assert!(matches!(super::heal(input), std::borrow::Cow::Borrowed(_)));
  }

  #[test]
  fn heal_underscore_italic() {
    let healed = super::heal("_italic text");
    assert_eq!(&*healed, "_italic text_");
  }

  #[test]
  fn heal_underscore_bold() {
    let healed = super::heal("__bold text");
    assert_eq!(&*healed, "__bold text__");
  }

  #[test]
  fn heal_underscore_bold_italic() {
    let healed = super::heal("___bold italic");
    assert!(healed.ends_with("___"));
  }

  #[test]
  fn heal_link_url_with_parens() {
    // URL with balanced parens like Wikipedia links. The inner () does not close the link.
    assert_eq!(super::heal("[wiki](https://en.wikipedia.org/wiki/Foo_(bar)"), "[wiki]()");
    let input = "[wiki](https://en.wikipedia.org/wiki/Foo_(bar)) and **more";
    assert_eq!(super::heal(input), "[wiki](https://en.wikipedia.org/wiki/Foo_(bar)) and **more**");
  }

  #[test]
  fn heal_footnote_ref_not_link() {
    // `[^1]` is a footnote reference, not a link.
    let input = "text[^1";
    let healed = super::heal(input);
    // Heal does not append `()` to a footnote reference.
    assert!(!healed.contains("]("), "Footnote ref should not be healed as link: {healed}");
  }

  #[test]
  fn heal_footnote_ref_complete() {
    let input = "text[^1]";
    assert!(matches!(super::heal(input), std::borrow::Cow::Borrowed(_)));
  }

  #[test]
  fn heal_image_unclosed_url() {
    let input = "![alt text](https://example.com/img.png";
    let healed = super::heal(input);
    assert_eq!(&*healed, "![alt text]()");
  }

  #[test]
  fn heal_image_unclosed_alt() {
    let input = "![alt text";
    let healed = super::heal(input);
    assert_eq!(&*healed, "![alt text]()");
  }

  /// A streamed linked image shows as a linked image from the first character of its alt text, and no
  /// bracket of the link shows as text. The image and the link have an empty URL until their `)` arrives.
  #[test]
  fn heal_a_linked_image() {
    let doc = r#"Intro

[![logo](img.png "T")](https://site "S") tail"#;
    let start = doc.find("[![l").unwrap() + "[![l".len();
    for end in start..=doc.len() {
      let healed = super::heal(&doc[..end]);
      let md = parse(&healed);
      let linked = md.tokens.iter().any(|t| matches!(t, Token::Image { link: Some(_), .. }));
      let bracket = md.tokens.iter().any(|t| matches!(t, Token::Text { text, .. } if text.contains(['[', ']'])));
      assert!(linked && !bracket, "{:?} heals to {healed:?}: {}", &doc[..end], describe(&md.tokens).join(", "));
    }
    assert_eq!(super::heal("[![logo](img.pn"), "[![logo]()]()");
    assert_eq!(super::heal("[![logo](img.png)"), "[![logo](img.png)]()");
    assert_eq!(super::heal("[![logo](img.png)](https://si"), "[![logo](img.png)]()");
  }

  /// A link cannot hold a link, so once a link forms, an open `[` before it is text, and heal closes only the
  /// innermost open link. A `[` in an earlier list item, heading or quote paragraph does not continue to the
  /// end. Finished text heals to itself.
  #[test]
  fn heal_closes_only_a_bracket_that_can_still_close_a_link() {
    for (input, healed) in [
      ("see [1, 2) and [link](https://x.com) then more text", "see [1, 2) and [link](https://x.com) then more text"),
      ("x in [0, 1) or [2, 3] and more text", "x in [0, 1) or [2, 3] and more text"),
      ("- range [0, 1)\n- see [docs", "- range [0, 1)\n- see [docs]()"),
      ("- range [0, 1)\n- see [docs](https://d", "- range [0, 1)\n- see [docs]()"),
      ("- range [0, 1)\n- more", "- range [0, 1)\n- more"),
      ("# Title [draft\nSee [the docs", "# Title [draft\nSee [the docs]()"),
      ("# Title [draft\nSee", "# Title [draft\nSee"),
      ("> quote [x\n>\n> see [y", "> quote [x\n>\n> see [y]()"),
      ("[a [b", "[a [b]()"),
      ("[[wiki", "[[wiki]()"),
      ("[see ![x](y) and [z", "[see ![x](y) and [z]()"),
      ("[a [b](u) c](v", "[a [b](u) c](v"),
      ("![a [b", "![a [b]()]()"),
      ("\\![a", "\\![a]()"),
    ] {
      assert_eq!(super::heal(input), healed, "{input:?}");
    }
  }

  #[test]
  fn heal_closed_underscores_no_change() {
    let input = "__bold__ and _italic_";
    assert_eq!(super::heal(input), input);
  }

  #[test]
  fn heal_inline_code_contains_stars() {
    // Stars inside inline code do not trigger emphasis healing. The stars at the end of the code
    // are a trailing marker run, so they show when the next character arrives.
    assert!(matches!(super::heal("`**not bold**` x"), std::borrow::Cow::Borrowed(_)));
    assert_eq!(super::heal("`**not bold**`"), "`**not bold`");
  }

  #[test]
  fn heal_multiple_links_second_unclosed() {
    let input = "[a](url1) and [b";
    let healed = super::heal(input);
    assert_eq!(&*healed, "[a](url1) and [b]()");
  }

  #[test]
  fn heal_tilde_fence_inline_ignored() {
    // Inline markers inside a closed tilde fence should not trigger healing.
    let input = "~~~\n**not bold\n~~~\n\nRegular text";
    assert!(matches!(super::heal(input), std::borrow::Cow::Borrowed(_)));
  }

  #[test]
  fn large_document() {
    let mut doc = String::new();
    for i in 0..100 {
      doc.push_str(&format!("# Heading {i}\n\nParagraph {i} with **bold** and *italic*.\n\n"));
      doc.push_str("```rust\nfn test() {}\n```\n\n");
      doc.push_str(&format!("- Item {i}\n"));
    }
    let md = parse(&doc);
    assert!(!md.tokens.is_empty());
  }

  #[test]
  fn link_with_title() {
    let md = parse("[click](https://example.com \"Example Title\")");
    let link = md.tokens.iter().find(|t| matches!(t, Token::Link { .. }));
    assert!(link.is_some());
    if let Some(Token::Link { text, href, title, .. }) = link {
      assert_eq!(text.as_ref(), "click");
      assert_eq!(href.as_ref(), "https://example.com");
      assert_eq!(title.as_deref(), Some("Example Title"));
    }
  }

  #[test]
  fn link_without_title() {
    let md = parse("[click](https://example.com)");
    let link = md.tokens.iter().find(|t| matches!(t, Token::Link { .. }));
    if let Some(Token::Link { title, .. }) = link {
      assert!(title.is_none());
    }
  }

  #[test]
  fn heal_opens_no_emphasis_at_a_star_with_a_space_after_it() {
    for input in ["* item one", "2 * 3 = 6", "* a\n* b\n* c", "a * b * c"] {
      assert!(matches!(super::heal(input), std::borrow::Cow::Borrowed(_)), "{input:?}");
    }
    assert_eq!(super::heal("* item with *emph"), "* item with *emph*");
  }

  #[test]
  fn heal_closes_no_emphasis_after_a_blank_line() {
    assert_eq!(super::heal("a *b\n\nnew para"), "a *b\n\nnew para");
    assert_eq!(super::heal("a `b\n\nnew para"), "a `b\n\nnew para");
    assert_eq!(super::heal("a *b\n\nnew **para"), "a *b\n\nnew **para**");
  }

  #[test]
  fn link_text_keeps_every_styled_run() {
    for (input, expected) in
      [("[**bold** and more](u)", "bold and more"), ("[a `b` c](u)", "a b c"), ("[two\nlines](u)", "two lines")]
    {
      let md = parse(input);
      let text: String = md.tokens.iter().filter(|t| matches!(t, Token::Link { .. })).map(|t| t.text()).collect();
      assert_eq!(text, expected, "{input:?}: {:?}", md.tokens);
    }
    let md = parse("| a |\n|---|\n| [x *y* z](u) |");
    let Some(Token::Table(data)) = md.tokens.first() else { panic!("expected a table") };
    assert_eq!(data.rows[0][0][0].text(), "x y z");
  }

  /// The runs of the links of `md`: the text of each run, and its bold, italic, strikethrough and inline code.
  fn link_runs(md: &str) -> Vec<(String, [bool; 4])> {
    let tokens = parse(md).tokens;
    tokens
      .iter()
      .filter_map(|token| match token {
        Token::Link { text, style, .. } => {
          Some((text.to_string(), [style.bold, style.italic, style.strikethrough, style.inline_code]))
        }
        _ => None,
      })
      .collect()
  }

  /// The formatting in the text of a link gives a run of the link for each style, as on GitHub. Each run keeps the
  /// style around the link too.
  #[test]
  fn link_text_keeps_the_style_of_each_run() {
    const PLAIN: [bool; 4] = [false; 4];
    let run = |text: &str, style: [bool; 4]| (text.to_owned(), style);
    assert_eq!(
      link_runs("[**bold**, *italic*, ~~struck~~ and `code` in a link](u)"),
      [
        run("bold", [true, false, false, false]),
        run(", ", PLAIN),
        run("italic", [false, true, false, false]),
        run(", ", PLAIN),
        run("struck", [false, false, true, false]),
        run(" and ", PLAIN),
        run("code", [false, false, false, true]),
        run(" in a link", PLAIN),
      ]
    );
    assert_eq!(
      link_runs("*[a **b** `c`](u)*"),
      [
        run("a ", [false, true, false, false]),
        run("b", [true, true, false, false]),
        run(" ", [false, true, false, false]),
        run("c", [false, true, false, true])
      ]
    );
    assert_eq!(link_runs("[plain](u)"), [run("plain", PLAIN)]);
  }

  /// Two links next to each other have an empty text between them, so that the tokens of one link are the link
  /// tokens next to each other.
  #[test]
  fn two_links_next_to_each_other_have_an_empty_text_between_them() {
    let md = parse("[a](u)[b](u) [c](u)");
    let kinds: Vec<String> = md
      .tokens
      .iter()
      .map(|token| match token {
        Token::Link { text, .. } => format!("link {text}"),
        Token::Text { text, .. } => format!("text {:?}", text.as_ref()),
        token => format!("{token:?}"),
      })
      .collect();
    assert_eq!(kinds, ["link a", "text \"\"", "link b", "text \" \"", "link c"]);
  }

  #[test]
  fn image_alt_keeps_every_styled_run() {
    let md = parse("![an *emph* alt](u)");
    assert!(matches!(md.tokens.first(), Some(Token::Image { alt, .. }) if alt.as_ref() == "an emph alt"));
  }

  /// A short form of each token, to compare the tokens of a linked image.
  fn describe(tokens: &[Token]) -> Vec<String> {
    tokens
      .iter()
      .map(|token| match token {
        Token::Link { text, href, .. } => format!("link {:?} {href}", text.as_ref()),
        Token::Image { alt, url, link: Some(link), .. } => format!("image {:?} {url} in {}", alt.as_ref(), link.href),
        Token::Image { alt, url, link: None, .. } => format!("image {:?} {url}", alt.as_ref()),
        token => format!("{token:?}"),
      })
      .collect()
  }

  /// A linked image is one image that holds the link. The link gives no token of its own, as in the HTML
  /// `<a href="https://site"><img src="img.png" alt="logo"></a>` that CommonMark gives.
  #[test]
  fn a_linked_image_gives_one_image_with_the_link() {
    let md = parse(r#"[![logo](img.png "T")](https://site "LT")"#);

    let [Token::Image { alt, url, title, link: Some(link), .. }] = md.tokens.as_slice() else {
      panic!("not one linked image in {:?}", md.tokens)
    };
    assert_eq!(
      (alt.as_ref(), url.as_ref(), title.as_deref(), link.href.as_ref(), link.title.as_deref()),
      ("logo", "img.png", Some("T"), "https://site", Some("LT"))
    );
  }

  /// The text of a link before and after an image gives a link token on each side of the image, in the
  /// order of the source.
  #[test]
  fn the_text_around_an_image_in_a_link_gives_links_in_order() {
    let md = parse("[see ![logo](img.png) here](https://site)");

    assert_eq!(
      describe(&md.tokens),
      [r#"link "see " https://site"#, r#"image "logo" img.png in https://site"#, r#"link " here" https://site"#]
    );
  }

  /// Each link token around an image keeps the style of its text, as a link without an image does: the style
  /// around the link, and a style inside the link.
  #[test]
  fn the_text_around_an_image_in_a_link_keeps_its_style() {
    for (text, bold) in
      [("[**bold ![a](u) x**](t)", true), ("**[bold ![a](u) x](t)**", true), ("[bold ![a](u) x](t)", false)]
    {
      let md = parse(text);
      let styles: Vec<_> = md
        .tokens
        .iter()
        .filter_map(|t| match t {
          Token::Link { text, style, .. } => Some((text.to_string(), style.bold)),
          _ => None,
        })
        .collect();
      assert_eq!(styles, [("bold ".to_owned(), bold), (" x".to_owned(), bold)], "{text:?}");
    }
  }

  /// CommonMark makes the text of a link in an image description part of the alt text.
  #[test]
  fn a_link_in_the_alt_text_of_an_image_gives_no_link() {
    let md = parse("![foo [bar](/url)](/url2)");

    assert_eq!(describe(&md.tokens), [r#"image "foo bar" /url2"#]);
  }

  #[test]
  fn a_linked_image_in_a_table_cell_gives_one_image_with_the_link() {
    let md = parse("| a |\n|---|\n| [![logo](img.png)](https://site) |");

    let Some(Token::Table(table)) = md.tokens.first() else { panic!("no table in {:?}", md.tokens) };
    assert_eq!(describe(&table.rows[0][0]), [r#"image "logo" img.png in https://site"#]);
  }

  /// CommonMark makes an image in the description of an image part of the alt text, so the outer image is the
  /// one image, in the text and in a table cell.
  #[test]
  fn an_image_in_the_alt_text_of_an_image_gives_one_image() {
    for (text, part) in
      [("![a ![b](u1) c](u2)", r#"image "a b c" u2"#), ("[![a ![b](u1) c](u2)](t)", r#"image "a b c" u2 in t"#)]
    {
      assert_eq!(describe(&parse(text).tokens), [part], "{text:?}");
      let table_text = format!("| h |\n|---|\n| {text} |");
      let md = parse(&table_text);
      let Some(Token::Table(table)) = md.tokens.first() else { panic!("no table in {:?}", md.tokens) };
      assert_eq!(describe(&table.rows[0][0]), [part], "{text:?} in a table cell");
    }
  }

  /// An HTML tag other than `<br>` and `<img>` in a link is text of the link, in its place, so it does not split
  /// the link.
  #[test]
  fn an_other_html_tag_in_a_link_is_text_of_the_link() {
    assert_eq!(describe(&parse("[a <span>b</span> c](t)").tokens), [r#"link "a <span>b</span> c" t"#]);
  }

  /// An `<img>` tag in a link is a linked image, as a markdown image is, in the text and in a table cell.
  #[test]
  fn an_img_tag_in_a_link_gives_an_image_with_the_link() {
    for (text, parts) in [
      (r#"[<img src="x.png">](t)"#, &[r#"image "" x.png in t"#][..]),
      (r#"[a <img src="x.png"> b](t)"#, &[r#"link "a " t"#, r#"image "" x.png in t"#, r#"link " b" t"#]),
    ] {
      assert_eq!(describe(&parse(text).tokens), parts, "{text:?}");
      let table_text = format!("| h |\n|---|\n| {text} |");
      let md = parse(&table_text);
      let Some(Token::Table(table)) = md.tokens.first() else { panic!("no table in {:?}", md.tokens) };
      assert_eq!(describe(&table.rows[0][0]), parts, "{text:?} in a table cell");
    }
  }

  /// A hard line break or a `<br>` in the text of a link stays between the parts of the link, in the order
  /// of the source.
  #[test]
  fn a_break_in_a_link_stays_in_the_order_of_the_text() {
    let parts = [r#"link "a" t"#, "Newline", r#"image "b" u in t"#, r#"link " c" t"#];
    for text in ["[a  \n![b](u) c](t)", "[a\\\n![b](u) c](t)", "[a<br>![b](u) c](t)"] {
      assert_eq!(describe(&parse(text).tokens), parts, "{text:?}");
    }
    let md = parse("| h |\n|---|\n| [a<br>![b](u) c](t) |");
    let Some(Token::Table(table)) = md.tokens.first() else { panic!("no table in {:?}", md.tokens) };
    assert_eq!(describe(&table.rows[0][0]), parts);
  }

  #[test]
  fn a_later_paragraph_of_a_loose_item_starts_its_own_row() {
    let md = parse("- a\n\n  b\n- c");
    let a = md.tokens.iter().position(|t| t.text() == "a").unwrap();
    let b = md.tokens.iter().position(|t| t.text() == "b").unwrap();
    assert!(md.tokens[a + 1..b].iter().any(Token::is_newline), "{:?}", md.tokens);
    // The empty marker before `b` sets the x of its row to the x of the item text.
    assert!(matches!(&md.tokens[b - 1], Token::ListMarker { marker, indent_level: 1 } if marker.is_empty()));
  }

  #[test]
  fn a_paragraph_after_a_nested_list_stays_in_its_item() {
    let md = parse("- a\n  - inner\n\n  after\n- b");
    let after = md.tokens.iter().position(|t| t.text() == "after").unwrap();
    assert!(matches!(&md.tokens[after - 1], Token::ListMarker { marker, indent_level: 1 } if marker.is_empty()));
  }

  #[test]
  fn a_code_block_in_an_item_starts_its_own_row() {
    let md = parse("- item\n\n  ```\n  code\n  ```\n- next");
    let code = md.tokens.iter().position(|t| matches!(t, Token::CodeBlock { .. })).unwrap();
    // A blank row separates the block from the item text, and an empty marker sets the x of the block
    // to the x of the item text.
    assert!(md.tokens[code - 3].is_newline() && md.tokens[code - 2].is_newline(), "{:?}", md.tokens);
    assert!(matches!(&md.tokens[code - 1], Token::ListMarker { marker, indent_level: 1 } if marker.is_empty()));
    // A blank row separates the block from the next item.
    assert!(md.tokens[code + 1].is_newline() && md.tokens[code + 2].is_newline(), "{:?}", md.tokens);
  }

  #[test]
  fn heal_closes_a_fence_with_a_run_like_its_opener() {
    assert_eq!(super::heal("~~~py\nprint()"), "~~~py\nprint()\n~~~");
    assert_eq!(super::heal("````md\n```rust\nx\n```"), "````md\n```rust\nx\n```\n````");
    let healed = super::heal("~~~py\nprint()");
    let md = parse(&healed);
    assert!(matches!(md.tokens.first(), Some(Token::CodeBlock { text, .. }) if text.as_ref() == "print()"));
  }

  #[test]
  fn heal_keeps_a_backtick_run_inside_a_tilde_fence_as_code() {
    let input = "~~~\n```\n~~~\n\ntext";
    assert!(matches!(super::heal(input), std::borrow::Cow::Borrowed(_)));
    assert_eq!(super::heal("~~~\n```\n~~~\n\n**bold"), "~~~\n```\n~~~\n\n**bold**");
  }

  #[test]
  fn heal_keeps_a_footnote_ref_at_the_end() {
    assert_eq!(super::heal("See note.[^1]"), "See note.[^1]");
    assert_eq!(super::heal("See [^1] and **more"), "See [^1] and **more**");
  }

  #[test]
  fn heal_table_counts_empty_cells() {
    assert_eq!(super::heal("| A | | C |\n"), "| A | | C |\n|---|---|---|");
    let healed = super::heal("| A | | C |\n");
    let md = parse(&healed);
    assert!(matches!(md.tokens.first(), Some(Token::Table(data)) if data.headers.len() == 3));
  }

  #[test]
  fn heal_table_adds_no_separator_after_a_blank_line() {
    assert!(matches!(super::heal("| A | B |\n\n"), std::borrow::Cow::Borrowed(_)));
  }

  #[test]
  fn inline_code_keeps_the_style_around_it() {
    let md = parse("# The `foo` fn and **bold `code`**");
    let code: Vec<_> = md
      .tokens
      .iter()
      .filter_map(|t| match t {
        Token::Text { style, .. } if style.inline_code => Some(style.clone()),
        _ => None,
      })
      .collect();
    assert_eq!(code.len(), 2);
    assert!(code.iter().all(|style| style.heading == Some(1)));
    assert!(code[1].bold);
  }

  #[test]
  fn a_link_keeps_the_style_around_it() {
    let md = parse("## See [docs](u) and *[more](v)*");
    let styles: Vec<_> = md
      .tokens
      .iter()
      .filter_map(|t| match t {
        Token::Link { style, .. } => Some(style.clone()),
        _ => None,
      })
      .collect();
    assert_eq!(styles.len(), 2);
    assert!(styles.iter().all(|style| style.heading == Some(2)));
    assert!(!styles[0].italic && styles[1].italic);
  }

  #[test]
  fn a_rule_ends_its_row() {
    // An HTML block after a rule starts its own row, with a blank row above it, as a paragraph does.
    let md = parse("---\n<div>x</div>");
    assert!(
      matches!(md.tokens.as_slice(), [Token::HorizontalRule, Token::Newline, Token::Newline, Token::Text { .. }]),
      "{:?}",
      md.tokens
    );
  }

  /// Markdown at the edges of a resume point: blocks that continue past a blank line, and blocks that
  /// end there.
  const RESUME_EDGES: &str = "Intro *one*\n\n- tight\n- list\n\n- loose\n\n  second paragraph\n\n  - nested\n\n    deeper\n\nAfter the list.\n\n1. one\n\n2. two\n\n3) three\n\nText\n\n> quote\n>\n> more quote\n\n> another quote\n\nPlain **bold** line.\n\n**Bold start** of a line.\n\n```\ncode\n\nnot a resume point\n```\n\n~~~\n```\n\ninside tilde\n~~~\n\n````md\n```rust\n\nx\n```\n````\n\n    indented code\n\n    more indented\n\nTitle\n=====\n\n---\n\n***\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\nAfter the table.\n\n- [x] done\n- [ ] not done\n\nSee [the docs][ref] and a footnote[^1].\n\n* star item\n\n+ plus item\n\nEnd *open emphasis\n\nLast paragraph.\n";

  /// The tokens of a parse, as hashes, which compare text and style whatever the string storage.
  fn token_hashes(tokens: &[Token<'_>]) -> Vec<u64> {
    use std::hash::{Hash, Hasher};
    tokens
      .iter()
      .map(|token| {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        token.hash(&mut hasher);
        hasher.finish()
      })
      .collect()
  }

  /// The markdown of each example, of each markdown fixture and of each streaming fixture.
  /// Linked images in the text, in a table cell and in a reference link, with text and breaks around them.
  const LINKED_IMAGES: &str = r#"Intro

[see ![logo](img.png "T") here](https://site "S")

Next [![a](u1)![b](u2)](t) and [a  
![c](u3)<br>d](t2)

| h |
|---|
| [x ![c](u3) y](t2) |

[![r](u4)][ref] and [<img src="u6" width="20">](t6)

[ref]: https://r

End [![z ![n](u7) w](u5)](t5).
"#;

  /// Empty fences, with and without a language, with a blank line, in a list item and in a blockquote.
  const EMPTY_FENCES: &str = "Intro\n\n```\n```\n\n```py\n```\n\n~~~\n\n~~~\n\n- item\n\n  ```\n  ```\n- next\n\n> ```\n> ```\n\nEnd.\n\n```py\n";

  /// Fences in list items: under a bullet, under an ordered marker, under a wide marker, in a nested item, and on
  /// the line of a list marker. Then a run of backticks in an indented code block.
  const LIST_ITEM_FENCES: &str = "Intro\n\n- Step:\n\n  ```bash\n  npm i\n  ```\n\n1. Step:\n   ```bash\n   npm i\n   ```\n\n10. Wide:\n\n    ~~~~\n    x\n    ~~~~\n\n- Outer\n  - Inner\n\n    ```\n    y\n    ```\n\n- ```sh\n  z\n  ```\n\nIndented:\n\n    ```\n    w\n\nDone.\n";

  /// Footnotes: a definition before and after its uses, a use after the definition, a label in another case, a use
  /// with no definition, and labels that the scan of uses cannot read: one with an escape and one on two lines.
  const FOOTNOTES: &str = "Intro with a note[^1] and a [^Late] note.\n\n[^1]: The note, defined early.\n\n    With a second paragraph.\n\nA paragraph after the note.\n\nAnother paragraph, with *emphasis*.\n\n- A list\n- of items\n\nThe first note again[^1], in a later paragraph.\n\nMore text after it.\n\n[^late]: Defined after its use, in another case.\n\nA paragraph after the second definition.\n\nA note that is never defined[^3].\n\nAn escaped label[^a\\]b], and a label on [^two\nlines].\n\n[^a\\]b]: The escaped label.\n\nThe end.\n";

  /// Link reference definitions: before and after their uses, a second definition of a label, a label in another
  /// case, definitions in a quote and in a list item, a label on two lines, and a definition whose title is on the
  /// next line.
  const LINK_DEFINITIONS: &str = "Intro [early], [late][l], [Case] and [none].\n\n[early]: https://early.example \"Early\"\n\nText after it.\n\nA second use of [early].\n\n[l]: https://late.example\n\n[CASE]: /case\n\n[early]: https://second.example\n\nA [late] use of [l] and [early].\n\n> [q]: /quoted\n\n[q] after a definition in a quote.\n\n- [item]: /in-a-list\n\n[item] after a definition in a list.\n\n[multi\nline]: /multi\n\n[multi line] after a label on two lines.\n\n[titled]: /titled\n'The title'\n\nA [titled] link.\n\nEnd.\n";

  /// HTML blocks: the kinds that run past a blank line, a kind that ends at one, an end on the line of the start, an
  /// HTML block in a list item, and a `<` that starts no block.
  const HTML_BLOCKS: &str = "Intro\n\n<!--\na comment\n\nwith a blank line\n-->\n\nAfter the comment.\n\n<pre>\ncode\n\nmore\n</pre>\n\nAfter pre.\n\n<PRE>\nupper\n\n</PRE>\n</pre>\n\n<script type=\"x\">\n\n</script>\n\n<style>\n\n</style>\n\n<textarea>\n\n</textarea>\n\n<div>\nhtml block\n</div>\n\nAfter div.\n\n<details><summary>S</summary>\n\nInside details.\n\n</details>\n\nText.\n\n<!-- one line -->\n\n<?php\n\necho 1; ?>\n\n<!DOCTYPE\n\nhtml>\n\n<![CDATA[\nx\n\ny\n]]>\n\n<preview>\n\nEnd.\n\n- <!--\n\n  in a list\n  -->\n\nAfter the list.\n\n<b>bold</b> text and a < sign.\n\nDone.\n";

  const SHOWCASE: &str = include_str!("../examples/markdown/showcase.md");

  fn stream_documents() -> Vec<String> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut docs = vec![
      RESUME_EDGES.to_string(),
      format!("{RESUME_EDGES}\n<div>late html</div>\n\nMore."),
      format!("{RESUME_EDGES}\n[ref]: https://example.com\n"),
      LINKED_IMAGES.to_string(),
      EMPTY_FENCES.to_string(),
      LIST_ITEM_FENCES.to_string(),
      FOOTNOTES.to_string(),
      LINK_DEFINITIONS.to_string(),
      HTML_BLOCKS.to_string(),
    ];
    for entry in std::fs::read_dir(root.join("examples/markdown")).unwrap() {
      let path = entry.unwrap().path();
      docs.push(std::fs::read_to_string(&path).unwrap());
    }
    for entry in std::fs::read_dir(root.join("tests/fixtures")).unwrap() {
      let path = entry.unwrap().path();
      let text = std::fs::read_to_string(&path).unwrap();
      if path.extension().is_some_and(|ext| ext == "md") {
        docs.push(text);
      } else {
        let deltas: Vec<String> = serde_json::from_str(&text).unwrap();
        docs.push(deltas.concat());
      }
    }
    docs
  }

  /// Stream each document one character at a time, as a label sees a reply arrive. At every prefix the
  /// incremental heal and parse must give what a full heal and parse give.
  ///
  /// The showcase is long, and a full parse at each of its prefixes makes the test slow, so the test streams it
  /// only with the `images` feature, as the showcase tests run, and in [`the_showcase_streams_as_a_full_parse`].
  #[test]
  fn an_incremental_parse_matches_a_full_parse_at_every_prefix() {
    let mut resumed = 0;
    for doc in stream_documents().iter().filter(|doc| *doc != SHOWCASE) {
      let ends: Vec<usize> = doc.char_indices().map(|(at, _)| at).skip(1).chain([doc.len()]).collect();
      resumed += stream_and_compare(doc, &ends).resumed;
    }
    assert!(resumed > 1000, "the incremental path ran only {resumed} times");
  }

  /// Stream the showcase, as [`an_incremental_parse_matches_a_full_parse_at_every_prefix`] streams each other
  /// document, at each prefix that ends with a character that can start, end or change a block or a label: a
  /// newline, a marker of a fence, a quote, a list, emphasis or a table, and a bracket or `<`. Most frames of the
  /// showcase, which has link reference definitions, footnotes and HTML blocks, keep tokens.
  ///
  /// The test does not depend on the features, so it runs only in the test run with the `images` feature, as the
  /// CI does, and `./check.sh`.
  #[test]
  #[cfg_attr(not(feature = "images"), ignore = "slow and the same with each feature, so it runs with `images`")]
  fn the_showcase_streams_as_a_full_parse() {
    let structural = ['\n', '`', '~', '<', '[', ']', '>', '*', '_', '|', '-'];
    let mut ends: Vec<usize> = SHOWCASE
      .char_indices()
      .filter(|&(_, c)| structural.contains(&c))
      .map(|(at, c)| at + c.len_utf8())
      .chain([SHOWCASE.len()])
      .collect();
    ends.dedup();
    let stream = stream_and_compare(SHOWCASE, &ends);
    let (kept, frames) = (stream.kept, stream.frames);
    assert!(kept * 10 >= frames * 9, "{kept} of {frames} frames of the showcase kept tokens");
  }

  /// How a document streamed in [`stream_and_compare`].
  struct Streamed {
    /// The frames that started from the state of the frame before with a resume point.
    resumed: usize,
    /// The frames that kept tokens of the frame before.
    kept: usize,
    frames: usize,
  }

  /// Stream `doc` to each of `ends`, with heal off and on, as a label sees a reply arrive. At each prefix the
  /// incremental heal and parse must give what a full heal and parse give.
  fn stream_and_compare(doc: &str, ends: &[usize]) -> Streamed {
    let mut streamed = Streamed { resumed: 0, kept: 0, frames: 0 };
    for healing in [false, true] {
      let mut state: Option<ParseState> = None;
      for &end in ends {
        let raw = &doc[..end];
        let text = match (&state, healing) {
          (Some(state), true) => state.heal(raw),
          (None, true) => heal(raw),
          (_, false) => Cow::Borrowed(raw),
        };
        if healing {
          assert_eq!(text, heal(raw), "incremental heal of {raw:?}");
        }
        streamed.resumed += usize::from(state.as_ref().is_some_and(|state| state.resume.is_some()));
        let next = ParseState::parse(&text, state.take());
        let full = parse(&text);
        assert_eq!(token_hashes(&next.tokens), token_hashes(&full.tokens), "incremental parse of {text:?}");
        streamed.frames += 1;
        streamed.kept += usize::from(next.kept_from.is_some_and(|(_, index)| index > 0));
        state = Some(next);
      }
    }
    streamed
  }

  /// [`stream_and_compare`] at every prefix of `doc`.
  fn assert_streams(doc: &str) {
    let ends: Vec<usize> = doc.char_indices().map(|(at, _)| at).skip(1).chain([doc.len()]).collect();
    stream_and_compare(doc, &ends);
  }

  /// A line in an HTML block that looks like a fence is HTML, and the blank line that ends a `<div>` block can be
  /// followed by a real fence, so a resume point depends on where pulldown-cmark ends each block.
  #[test]
  fn a_fence_in_an_html_block_streams_as_a_full_parse() {
    assert_streams("<details>\n```py\nx = 1\n\ny = 2\n```\n</details>\n\nAfter.\n\nMore.\n");
    assert_streams("<!--\n```js\nold\n-->\n\n```\n\nfoo\n\nbar\n");
    assert_streams("<v>\n```\n\n```\n\ne\n");
  }

  /// An HTML block in a quote ends at the first line without a `>`, and that line can start another HTML block that
  /// runs past blank lines.
  #[test]
  fn an_html_block_on_the_line_that_ends_a_quote_streams_as_a_full_parse() {
    assert_streams("> <pre>\n<!-- </pre>\n\nfoo\n\nbar -->\n\nbaz\n");
    assert_streams("> <pre>\n```\n\n</pre>\n\nfoo\n\n```\n\nbar\n");
  }

  /// A closing fence with a tab or a no-break space after it closes no fence in pulldown-cmark, and a lone `\r` ends
  /// a line. A list marker that cannot interrupt a paragraph opens no fence.
  #[test]
  fn a_fence_that_the_heal_scan_reads_differently_streams_as_a_full_parse() {
    assert_streams("```\na\n```\t\n\nb\n\nc\n");
    assert_streams("```\na\n```\u{a0}\n\nb\n\nc\n\n```\n\nd\n");
    assert_streams("a\r```\n\nb\n\nc\n");
    assert_streams("Text\n2. ```\n   <!--\n\nfoo\n\nbar\n\nbaz -->\n\nqux\n");
  }

  /// pulldown-cmark joins only ASCII whitespace in a label, so `[foo\u{a0}bar]` and `[foo bar]` are two labels.
  #[test]
  fn a_label_with_a_non_ascii_space_streams_as_a_full_parse() {
    assert_streams("[foo bar]: /a\n\nUse [foo\u{a0}bar].\n\nMore.\n\n[foo\u{a0}bar]: /b\n");
    assert_streams("[foo\u{b}bar]: /a\n\nUse [foo bar].\n\nMore.\n\n[foo bar]: /b\n");
  }

  /// Heal closes a fence only with a run that pulldown-cmark takes as a closing fence: spaces may follow it, but not
  /// a tab or a no-break space.
  #[test]
  fn heal_takes_a_run_with_a_tab_after_it_as_code() {
    for (md, code) in [("```\na\n```  ", "a"), ("```\na\n```\t", "a\n```\t"), ("```\na\n```\u{a0}", "a\n```\u{a0}")] {
      let healed = heal(md);
      assert_eq!(healed == md, code == "a", "{md:?} heals to {healed:?}");
      assert_eq!(code_blocks(&healed), [(code.to_owned(), None)], "{healed:?}");
    }
  }

  /// A closing fence that a chunk of a reply with CRLF line endings ends between its `\r` and its `\n` closes the
  /// fence: `str::lines` keeps that `\r` on the last line.
  #[test]
  fn heal_takes_a_run_with_a_lone_cr_after_it_as_a_closing_fence() {
    for md in ["```\na\n```\r", "```\r\na\r\n```\r", "> ```\r\n> a\r\n> ```\r"] {
      assert_eq!(heal(md), md);
    }
  }

  /// Paragraphs that use a label, after its definition at the top, with a paragraph without a use after each: the
  /// incremental parse keeps tokens, and each frame parses the text once.
  #[test]
  fn each_paragraph_can_use_a_definition_at_the_top() {
    for (head, use_) in [("[docs]: https://docs.example", "[docs]"), ("Intro[^1].\n\n[^1]: The note.", "[^1]")] {
      let paragraphs: String = (0..30)
        .map(|n| format!("Paragraph {n} uses {use_} in its text.\n\nParagraph {n} uses no label.\n\n"))
        .collect();
      let doc = format!("{head}\n\n{paragraphs}");
      let mut state: Option<ParseState> = None;
      let (mut kept, mut frames, mut parses) = (0, 0, 0);
      for end in doc.char_indices().map(|(at, _)| at).skip(1).chain([doc.len()]) {
        let raw = &doc[..end];
        let text = state.as_ref().map_or_else(|| heal(raw), |state| state.heal(raw));
        PARSES.with(|count| count.set(0));
        let next = ParseState::parse(&text, state.take());
        parses = parses.max(PARSES.with(|count| count.get()));
        assert_eq!(token_hashes(&next.tokens), token_hashes(&parse(&text).tokens), "{text:?}");
        frames += 1;
        kept += usize::from(next.kept_from.is_some_and(|(_, index)| index > 0));
        state = Some(next);
      }
      assert_eq!(parses, 1, "{use_}: a frame parsed {parses} times");
      if !use_.starts_with("[^") {
        assert!(kept * 10 >= frames * 9, "{use_}: {kept} of {frames} frames kept tokens");
      }
    }
  }

  /// pulldown-cmark stops expanding reference links at 100 KB of destinations, so a text whose links expand more
  /// than that shows the last ones as text.
  #[test]
  fn a_text_that_expands_past_the_limit_streams_as_a_full_parse() {
    let mut doc = format!("[a]: /{}\n\n", "x".repeat(1000));
    for n in 0..120 {
      doc.push_str(&format!("Use {n} of [a] and [a].\n\n"));
    }
    let ends: Vec<usize> = doc.match_indices('\n').map(|(at, _)| at + 1).chain([doc.len() - 5]).collect();
    stream_and_compare(&doc, &ends);
    assert!(parse(&doc).tokens.iter().any(|token| matches!(token, Token::Text { text, .. } if text.contains("[a]"))));
  }

  /// `head` and then paragraphs, and the number of frames after `head` that the incremental parse kept the tokens
  /// of `head`, out of the frames after `head`, as a label streams the text with heal on.
  fn frames_that_keep(head: &str) -> (usize, usize) {
    let paragraphs: String = (0..30).map(|n| format!("Paragraph {n} after the head, with *some* text.\n\n")).collect();
    let doc = format!("{head}\n\n{paragraphs}");
    let head_tokens = parse(head).tokens.len();
    let mut state: Option<ParseState> = None;
    let (mut kept, mut frames) = (0, 0);
    for end in doc.char_indices().map(|(at, _)| at).skip(1).chain([doc.len()]) {
      let raw = &doc[..end];
      let text = state.as_ref().map_or_else(|| heal(raw), |state| state.heal(raw));
      let next = ParseState::parse(&text, state.take());
      if end > head.len() + 2 {
        frames += 1;
        kept += usize::from(next.kept_from.is_some_and(|(_, index)| index >= head_tokens));
      }
      state = Some(next);
    }
    (kept, frames)
  }

  /// A footnote definition, a link reference definition or an HTML block early in a reply does not stop the
  /// incremental parse of the text after it.
  #[test]
  fn the_parse_resumes_after_a_definition_or_an_html_block() {
    let mut failures = Vec::new();
    for head in [
      "Intro with a note[^1].\n\n[^1]: The note.",
      "Intro with a [link].\n\n[link]: https://example.com",
      "Intro\n\n<!--\na comment\n\nwith a blank line\n-->",
      "Intro\n\n<pre>\ncode\n\nmore\n</pre>",
      "Intro\n\n<div>\nhtml\n</div>",
      "Intro\n\n<b>bold</b> text.",
    ] {
      let (kept, frames) = frames_that_keep(head);
      if kept * 10 < frames * 9 {
        failures.push(format!("{head:?}: {kept} of {frames} frames after it kept its tokens"));
      }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
  }

  /// The starts of the resume points of `s`.
  fn resume_starts(s: &str) -> Vec<usize> {
    parse_tail(s, 0, &[], &Labels::default()).points.into_iter().map(|(point, _)| point.byte).collect()
  }

  /// An HTML block has no resume point in it. A block that runs past blank lines ends on the line of its end, or
  /// with its quote, as pulldown-cmark says. A `<` in code changes nothing.
  #[test]
  fn no_resume_point_inside_an_html_block() {
    assert_eq!(resume_starts("a\n\nb\n\nc\n"), [3, 6]);
    assert_eq!(resume_starts("a\n\n<!--\n\nc\n-->\n\nd\n"), [3, 16]);
    assert_eq!(resume_starts("a\n\n<!--\n\nc\n"), [3]);
    assert_eq!(resume_starts("a\n\n<pre class=\"x\">\n\nc\n\n</pre>\n\nd\n"), [3, 31]);
    assert_eq!(resume_starts("a\n\n<pre>\n\nc\n</PRE>\n\nd\n"), [3]);
    assert_eq!(resume_starts("a\n\n<!DOCTYPE\n\nhtml>\n\nd\n"), [3, 21]);
    assert_eq!(resume_starts("a\n\n> <?x\n\nc ?>\n\nd\n"), [10, 16]);
    // The block ends on its first line, or at a blank line.
    assert_eq!(resume_starts("<!-- a -->\n\nb\n\n<div>\n\nc\n\n<preview>\n\nd\n"), [12, 15, 22, 25, 36]);
    // The heal scan takes a run in a `<div>` block as a fence, up to the next run. pulldown-cmark takes it as HTML,
    // up to the blank line, and the next run opens a fence. Neither has a resume point.
    assert_eq!(resume_starts("<div>\n```\n\nc\n\n```\n\nd\n"), [0usize; 0]);
    // A line in a fence is code, so a `<` there changes nothing.
    assert_eq!(resume_starts("a\n\n```\n<!--\n```\n\nc\n"), [3, 17]);
    // Indented code holds no HTML block.
    assert_eq!(resume_starts("a\n\n    <!--\n\nc\n"), [13]);
  }

  #[test]
  fn no_resume_point_inside_a_list_a_quote_or_a_fence() {
    for doc in
      ["- a\n\n- b\n", "- a\n\n  b\n", "1. a\n\n2. b\n", "> a\n\n> b\n", "```\na\n\nb\n```\n", "    a\n\n    b\n"]
    {
      assert!(resume_starts(doc).is_empty(), "{doc:?}");
    }
    assert_eq!(resume_starts("- a\n\nb\n"), [5]);
    // The line of a resume point must be complete, so that the text decides what it starts.
    assert!(resume_starts("a\n\nb").is_empty());
  }

  /// A resume point between a footnote definition and a use of its label is a tie, and a resume point between a use
  /// and a later definition is not. A link reference definition is no tie.
  #[test]
  fn a_resume_point_between_a_footnote_definition_and_a_use_ties() {
    let ties = |s: &str| {
      let tail = parse_tail(s, 0, &[], &Labels::default());
      tail.points.iter().map(|(point, _)| tail.scan.ties(point.byte)).collect::<Vec<_>>()
    };
    assert_eq!(ties("[^1]: a\n\nb\n\nc[^1]\n\nd\n"), [true, true, false]);
    assert_eq!(ties("a[^1]\n\n[^1]: b\n\nc\n"), [false, false]);
    assert_eq!(ties("[A]: /a\n\nb\n\nc [a]\n\nd\n"), [false, false, false]);
    assert_eq!(ties("[a]: /a\n\nb [c]\n\nd\n"), [false, false]);
    // A use whose label the scan cannot read ties to each footnote definition on the other side.
    assert_eq!(ties("[^1]: a\n\nb\n\nc[^x\ny]\n\nd\n"), [true, true, false]);
    assert_eq!(ties("a[^x\\]y]\n\nb\n\n[^2]: c\n\nd\n"), [true, true, false]);
  }

  #[test]
  fn links_in_table() {
    let md = parse("| Col |\n|-----|\n| [link](https://example.com) |");
    let table = md.tokens.iter().find(|t| matches!(t, Token::Table(_)));
    assert!(table.is_some());
    if let Some(Token::Table(data)) = table {
      assert!(!data.rows.is_empty());
      let cell = &data.rows[0][0];
      let has_link = cell.iter().any(|t| matches!(t, Token::Link { .. }));
      assert!(has_link, "Expected a Link token in table cell, got: {cell:?}");
    }
  }
}

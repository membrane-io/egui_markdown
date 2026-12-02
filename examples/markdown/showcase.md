# egui_markdown showcase

This document uses each markdown construct that egui_markdown renders, in its usual forms and its tricky
ones. Each numbered section stands alone, so that a bug report can name it, as in "showcase §7, the linked
image". `cargo run --example showcase` shows it with controls for each option of the label.

## 1. Paragraphs and line breaks

A paragraph is one or more lines of text. A single newline in the source is a soft break, so
these two lines join into one paragraph, which wraps at the width of the label.

A line that ends with two spaces  
ends with a hard break. A line that ends with a backslash\
ends with a hard break too.

The spaces at the start of a line go away:
   this line has three spaces before it in the source.

Two blank lines between paragraphs


give the same gap as one blank line.

A backslash at the end of a paragraph is text\

## 2. Headings

# Heading 1 with *italic*
## Heading 2 with **bold**
### Heading 3 with `code`
#### Heading 4 with a [link](https://github.com/membrane-io/egui_markdown)
##### Heading 5 with ~~strikethrough~~
###### Heading 6, the smallest

####### Seven hashes make a paragraph, not a heading.

#A hash without a space after it makes a paragraph too.

### Closing hashes are not part of the heading ###

Setext heading 1
================

Setext heading 2 with *emphasis*
--------------------------------

A setext heading
can span two lines
---

\# An escaped hash makes a paragraph.

## 3. Emphasis and strikethrough

*Italic with stars* and _italic with underscores_.
**Bold with stars** and __bold with underscores__.
***Bold italic*** and ___bold italic___.
**Bold with *italic* inside** and *italic with **bold** inside*.
~~Strikethrough~~, ~one tilde~, and ~~strikethrough with **bold** and `code` inside~~.

In a word, snake_case_name keeps its underscores, but un*believ*able has italic in the middle.
A lone * star, a lone _ underscore, 2 * 3 * 4 and a*b stay text.
**Bold that never closes shows its stars, and so does *italic that never closes.

**Bold across
a soft break** works, but **bold across

a blank line** does not.

## 4. Backslash escapes and character references

\*Not italic\*, \_not italic\_, \`not code\`, \[not a link\](https://example.com), \<not a tag\>, \~\~not
struck\~\~, and a backslash: \\. A backslash before a letter or a digit stays: \a \1.

\# This line would be a heading.

\- This line would be a list item.

1\. This line would be an ordered list item.

\> This line would be a quote.

\| This | line | would | be | a | table |
\|---|---|---|---|---|---|

Named references: &copy; &amp; &lt;tag&gt; &quot;quoted&quot; &hellip; &ouml; &frac34; &mdash; and a
no-break&nbsp;space.
Numeric references: &#35; &#169; &#x1F600; &#X22;. Not references: &nosuchentity; and a lone &.
In code they stay as written: `&copy; \*`.

## 5. Inline code

Inline `code`, ``code with a ` backtick``, ```code with `` two```, and `` `starts with a backtick ``.
One space at each end goes away, so `` ` `` is one backtick. A span keeps `*stars*`, `_underscores_`,
`[brackets](url)`, `<b>tags</b>` and `&copy;` as written.
A span over a soft break `joins the
two lines` with a space.
A long span wraps: `let value = some_function_with_a_long_name(argument_one, argument_two, argument_three);`
An unmatched `` backtick run stays text.

## 6. Links

- Inline: [egui](https://github.com/emilk/egui).
- With a title in double quotes: [egui](https://github.com/emilk/egui "The egui repository"), in single
  quotes: [egui](https://github.com/emilk/egui 'Single quotes'), and in parentheses:
  [egui](https://github.com/emilk/egui (Parentheses)).
- With formatting inside: [**bold**, *italic* and `code` in a link](https://github.com/emilk/egui).
- Angle brackets allow spaces in the destination: [a file](<docs/a file.md>).
- Parentheses in the destination: [Rust](https://en.wikipedia.org/wiki/Rust_(programming_language)).
- A relative link: [the changelog](CHANGELOG.md), and a fragment: [section 6](#6-links).
- Reference links, full: [egui][egui-ref], collapsed: [egui-ref][], and shortcut: [egui-ref]. A label
  ignores case: [EGUI-REF].
- A reference with a title: [pulldown-cmark][pd].
- An undefined reference stays text: [no such reference][nope].
- Autolinks: <https://github.com/membrane-io/egui_markdown> and <mail@example.com>.
- A link with no text: [](https://example.com), and a link with an empty destination: [empty]().
- Brackets that are not links: [0, 1) and [2, 3].
- A link that wraps: [this link text is long enough to wrap onto the next row of the label at a narrow
  width](https://example.com).

[egui-ref]: https://github.com/emilk/egui
[pd]: https://github.com/pulldown-cmark/pulldown-cmark
  "pulldown-cmark on GitHub"
[unused]: https://example.com/unused

## 7. Images

An embedded image with a title. The example includes it with `ctx.include_bytes`, so it is always there:

![The markdown mark](bytes://showcase.png "The embedded image")

A remote image, which the label loads with the `images` feature when the link handler allows it:

![Ferris the crab](https://raw.githubusercontent.com/emilk/egui/main/crates/egui/assets/ferris.png)

HTML images with a width and a height, and with only a width:
<img src="bytes://showcase.png" width="60" height="20" alt="A squashed mark">
<img src="bytes://showcase.png" width="40" alt="A small mark">

A linked image: [![The mark, a link to the repository](bytes://showcase.png)](https://github.com/membrane-io/egui_markdown "The repository")

An image with no alt text: ![](bytes://showcase.png)

An image in ![the mark](bytes://showcase.png) a sentence, and a reference-style image: ![the mark][mark].

An image that does not exist: ![A missing image](bytes://missing.png)

[mark]: bytes://showcase.png

## 8. Raw HTML

The label renders two tags. `<br>` breaks the line<br>here, and `<img>` shows an image (see section 7).
A self-closing <br/> break, a spaced <br /> break and an uppercase <BR> break.
Every other tag shows as written: <kbd>Ctrl</kbd> + <kbd>C</kbd>, <span style="color: red">a span</span>,
<sup>sup</sup> and <u>underline</u>.

An HTML block shows as written too:

<div align="center">
  A div with <b>bold</b> text.
</div>

<details>
<summary>A details element</summary>

The content of the details element is markdown: **bold**.

</details>

<!-- An HTML comment shows as written. -->

## 9. Block quotes

> A quote with **bold**, *italic* and a [link](https://example.com).
> This line continues the same paragraph.

> A quote with two paragraphs.
>
> The second paragraph.

> A lazy continuation line:
this line has no marker, but it belongs to the quote.

> Nested quotes:
> > Level two.
> > > Level three, with a line of text long enough to wrap onto the next row inside the three bars.

> ### A heading in a quote
>
> - A list in a quote
> - Its second item
>   1. A nested ordered item
>
> ```rust
> // A code block in a quote.
> let x = 1;
> ```
>
> ---
>
> | A table | in a quote |
> |---------|------------|
> | cell    | cell       |

Text right after a quote.

## 10. Bullet lists

A tight list with `-`:

- First item
- Second item with **bold**, *italic*, `code` and a [link](https://example.com)
- Third item, with a line of text long enough to wrap, so that the wrapped row lines up with the text and
  not with the bullet

A list with `*`, and one with `+`:

* Star one
* Star two

+ Plus one
+ Plus two

A loose list, with a blank line between its items:

- First item

- Second item

Four levels, bullets and numbers mixed:

- Level one
  1. Level two, ordered
     - Level three, a bullet
       1. Level four, ordered
       2. Level four, second item
     - Level three, second item
  2. Level two, second item
- Level one, second item

An item with more than one block:

- The first paragraph of the item.

  The second paragraph of the item.

  > A quote in the item.

- The next item.

An item that starts with a blank line:

-
  The text of the item is on the next line.

## 11. Ordered lists

1. First
2. Second
3. Third

A list that starts at 7, and gets wider at 10:

7. Seven
8. Eight
9. Nine
10. Ten
11. Eleven

A list with `)` delimiters:

1) One
2) Two

A list counts from its first number, whatever the other numbers are:

3. Three
1. Four
9. Five

A list that starts at 0:

0. Zero
1. One

A list with long numbers:

998. Nine hundred and ninety-eight
999. Nine hundred and ninety-nine
1000. One thousand

Items with more than one paragraph:

1. The first paragraph of item one.

   The second paragraph of item one.

       Indented code in the item.

2. The second item.

## 12. Task lists

- [x] A done task
- [ ] An open task
- [X] A done task with a capital X
- A plain item in the same list
- [ ] A task with **bold**, `code` and a [link](https://example.com), long enough to wrap onto a second row
  - [x] A nested done task
  - [ ] A nested open task
    - [ ] Three levels deep

1. [x] An ordered task
2. [ ] Another ordered task

> - [x] A task in a quote
> - [ ] Another task in a quote

Without a space after the box, an item is not a task:

- [ ]not a task
- [x]not a task either

## 13. Code in lists and quotes

- A fence on the marker line of the next item:
- ```bash
  cargo run --example showcase
  ```
- An item with a code block after its text:

  ```rust
  fn main() {
      println!("in a list item");
  }
  ```

- A nested list:
  1. An ordered item with code:

     ```toml
     [dependencies]
     egui_markdown = "0.2"
     ```

  2. The next item.

> A quote with code:
>
> ```python
> print("in a quote")
> ```
>
> > A nested quote with indented code:
> >
> >     four spaces of indent

- > A quote in a list item, with code:
  >
  > ```json
  > {"in": ["a quote", "in a list item"]}
  > ```

## 14. Fenced code

```rust
// Rust
fn main() {
    let names = ["egui", "markdown"];
    for name in names {
        println!("Hello, {name}!");
    }
}
```

```python
# Python
def greet(name: str) -> str:
    return f"Hello, {name}!"
```

```ts
// TypeScript, as JavaScript without `extra_syntaxes`
const greet = (name: string): string => `Hello, ${name}!`;
```

```json
{ "name": "egui_markdown", "version": "0.2.0", "features": ["images"] }
```

```toml
[package]
name = "egui_markdown" # TOML
```

```shell
cargo test --features images # shell
```

```sh
echo "sh"
```

```made-up-language
An unknown language shows as plain code.
```

```
A fence with no info string.
```

```rust ignore title="extra words"
// An info string with words after the language.
let x = 1;
```

~~~markdown
A tilde fence can hold a backtick fence:
```rust
let x = 1;
```
~~~

````md
A fence of four backticks can hold a fence of three:
```
inner
```
````

An empty fence:

```
```

A fence with blank lines inside:

```text
first line


after two blank lines
```

A very long line, which scrolls with `scroll_code_blocks`, and wraps without it:

```rust
let very_long_line = "This line is much wider than the label, so it scrolls horizontally when scroll_code_blocks is on, and wraps when it is off.";
```

A fence that never closes ends with its container:

> ```
> an unclosed fence in a quote

After the quote.

## 15. Indented code

A paragraph, a blank line, and four spaces of indent:

    fn indented() {
        // An indented code block has no language.
    }

    A blank line in an indented block keeps the block going.

An indented line right after a line of a paragraph
    continues the paragraph, and is not code.

	A tab counts as four spaces.

## 16. Tables

| Default | Left | Center | Right |
|---------|:-----|:------:|------:|
| a | b | c | d |
| longer cell | longer cell | longer cell | longer cell |
| 1 | 22 | 333 | 4444 |

| Inline content | Example |
|---|---|
| Code | `let x = 1;` |
| Link | [egui](https://github.com/emilk/egui "The egui repository") |
| Image | ![mark](bytes://showcase.png) |
| Break | one<br>two |
| Escaped pipe | a \| b |
| Pipe in code | `a \| b` |
| Formatting | **bold**, *italic* and ~~struck~~ |
| Empty | |

A table with a header only:

| Only | A | Header |
|------|---|--------|

A row with fewer cells, and a row with more:

| a | b | c |
|---|---|---|
| 1 |
| 1 | 2 | 3 | 4 |

A wide table, which scrolls:

| Column 1 | Column 2 | Column 3 | Column 4 | Column 5 | Column 6 | Column 7 | Column 8 |
|---|---|---|---|---|---|---|---|
| A cell with a long text that does not fit | another long cell of text | `some_long_inline_code()` | more text | 12345678901234567890 | [a link](https://example.com) | yet more | the end |

A table without pipes at the ends:

Name | Value
--- | ---:
pi | 3.14159
e | 2.71828

## 17. Thematic breaks

Three dashes:

---

Three stars:

***

Three underscores:

___

With spaces, and long:

- - -

* * * * * * *

_____________________________________

A line of a paragraph right before `***` ends the paragraph. (With `---`, it would be a setext heading.)
***
Text right after a break.

## 18. Footnotes

A sentence with a footnote[^1], a named footnote[^note], and the first footnote again[^1].
A footnote reference in **bold text[^bold]**.

[^1]: The first footnote.
[^note]: A named footnote with `code` and a [link](https://example.com).
[^bold]: A footnote with two paragraphs.

    The second paragraph of the footnote, indented by four spaces.

A reference to a footnote with no definition[^missing] stays text.

## 19. Non-ASCII text

Accents: café, naïve, Ångström, Øresund, Łódź, Straße.
A combining mark: é is an e and a combining acute accent.
Symbols: → ← ↑ ↓ ✓ ✗ ° ± × ÷ ≤ ≥ ≠ ∞ € £ ¥ © ™.
Emoji: 😀 🎉 🚀 🦀 👍🏽 👩‍💻 🇳🇴.
Greek and Cyrillic: Γειά σου κόσμε, Привет, мир.
Chinese: 你好，世界。 Japanese: こんにちは。 Korean: 안녕하세요.
Right to left: Arabic مرحبا بالعالم and Hebrew שלום עולם.

The default fonts of egui have no CJK, Arabic or Hebrew glyphs, and lack some symbols and emoji. A native eframe
app, such as this example, draws those characters with the fonts of the system, through the `system_fonts`
feature of eframe, on by default. Without it, on the web, and in the snapshot tests, they show as boxes unless
the app adds a font. egui lays out right-to-left text from left to right.

## 20. Long words and URLs

A long word with dashes: Pneumonoultramicroscopicsilicovolcanoconiosis-and-more-letters-with-dashes-in-between.
A long word with no break at all: Aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.
A long URL as text: https://github.com/membrane-io/egui_markdown/blob/main/src/layout.rs?query=a-long-query#fragment
A long autolink: <https://github.com/membrane-io/egui_markdown/blob/main/examples/markdown/showcase.md#a-long-fragment>
Long inline code: `aVeryLongIdentifierInInlineCodeWithNoSpacesThatMustBreakSomewhereToFitTheLabel`
**A long bold word: Supercalifragilisticexpialidocious-Supercalifragilisticexpialidocious**

## 21. The link handler

The `LinkHandler` of the example gives these links their look. With the link handler off, each one is a
plain link.

- An app link with its own color and tooltip: [Settings](app://settings).
- A mention with a custom layout: [Ada](user://ada).
- Status badges in the text: the build is [passing](status://passing), and the deploy is
  [failing](status://failing).
- A badge at the end of a long line moves to the next row when it does not fit: the release check is
  [failing](status://failing).

A card is a block widget, with rows of its own:

[Release notes](card://release-notes)

A card in a paragraph splits the paragraph: before [Inline card](card://inline-card) after.

| Links in a table | use the handler too |
|---|---|
| [Settings](app://settings) | [passing](status://passing) |
| [Ada](user://ada) | [egui](https://github.com/emilk/egui) |

## 22. Not supported

The parser does not support these extensions, so each one shows as plain text, or as the CommonMark that it
is made of.

Math: $x^2 + y^2 = z^2$ and $$a^2 + b^2 = c^2$$.

Highlight: ==marked text==.

Bare URLs, which GitHub turns into links: https://github.com/emilk/egui and www.example.com.

### Heading attributes {#custom-id .custom-class}

Definition list
: A definition, which some flavors of markdown support.

> [!NOTE]
> A GitHub alert is a quote whose first line is text.

Emoji shortcodes: :smile: and :rocket:.

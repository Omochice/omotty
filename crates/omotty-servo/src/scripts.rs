//! The scripts omotty runs in a page on demand, for what only the page's own DOM can answer, and how their answers are read.

use omotty_core::domain::geometry::Rect;
use omotty_core::port::pages::FieldOutcome;
use servo::JSValue;

/// Lists the part in view of what can be clicked, as `[left, top, width, height, ...]` in CSS pixels from the viewport's top-left corner.
///
/// Each rectangle is cut to the viewport, so that its centre lies on the page.
pub const CLICKABLE: &str = r#"(() => {
  const selector = "a[href], button, input, select, textarea, summary, [onclick], [role=button], [role=link], [tabindex]";
  // Subtracting the clipped edges of a span that needs no clipping could round its size.
  // Keeping the size as it came leaves a rectangle in full view exactly as the page reported it.
  const clip = (start, size, limit) => {
    const from = Math.max(start, 0);
    const to = Math.min(start + size, limit);
    return [from, from === start && to === start + size ? size : to - from];
  };
  const out = [];
  for (const element of document.querySelectorAll(selector)) {
    const rect = element.getBoundingClientRect();
    const [left, width] = clip(rect.left, rect.width, innerWidth);
    const [top, height] = clip(rect.top, rect.height, innerHeight);
    if (width > 0 && height > 0) {
      out.push(left, top, width, height);
    }
  }
  return out;
})()"#;

/// A function that answers what the focus is inside of, from the outermost shadow host or frame to the innermost element.
// A macro rather than a constant, because `concat!` takes only literals.
macro_rules! focus_path {
    () => {
        r#"(() => {
  // The document names only the shadow host or the frame that the focus is somewhere inside of.
  const inside = (element) => {
    if (element.shadowRoot) return element.shadowRoot.activeElement;
    try {
      return element.contentDocument && element.contentDocument.activeElement;
    } catch {
      return null;
    }
  };
  const path = [];
  // A page in which nothing has the focus names its body, which may be editable as a whole.
  // That of a frame is taken at its word, because the frame was entered and its keys go to the body.
  const outermost = document.activeElement?.matches(":focus") ? document.activeElement : null;
  for (let element = outermost; element; element = inside(element)) path.push(element);
  return path;
})"#
    };
}

/// A function that answers the element holding the focus, or nothing when none does.
macro_rules! focused_element {
    () => {
        concat!("(() => ", focus_path!(), "().at(-1))")
    };
}

/// Leaves whatever input holds the focus, so that keys reach omotty's commands again.
// A frame has to be left as well, since keys go on to a frame in which nothing has the focus.
pub const BLUR: &str = concat!(
    "for (const element of ",
    focus_path!(),
    "().reverse()) element.blur?.()"
);

/// Whether the focus is in an element the page made editable, which Servo does not report as it does inputs.
pub const EDITABLE_FOCUSED: &str = concat!("!!", focused_element!(), "()?.isContentEditable");

/// Finds every occurrence of `text` the page renders, ignoring case, and selects the first.
///
/// Text the page does not render, such as that of a script, a style sheet or a hidden element, is skipped, since selecting it would show nothing.
pub fn find(text: &str) -> String {
    format!(
        r#"(() => {{
  const needle = {needle};
  const matches = [];
  // Asking the text node itself through a Range would be simpler, but Servo gives text no client rects.
  // An element shown with display: contents has none of its own either, so the box that decides is that of the nearest ancestor that makes one.
  const rendered = (node) => {{
    let element = node.parentElement;
    while (element && getComputedStyle(element).getPropertyValue("display") === "contents") {{
      element = element.parentElement;
    }}
    return element === null || element.getClientRects().length > 0;
  }};
  if (needle !== "" && document.body) {{
    // Lowercasing the text instead could change its length, as "İ" does, and so misplace every later match in the node.
    // Under the u flag only syntax characters and the slash may be escaped, so nothing else is.
    const pattern = new RegExp(needle.replace(/[.*+?^${{}}()|[\]\\\/]/g, "\\$&"), "giu");
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {{
      // A filter on the walker would look up the style of every text node, where only those holding a match need it.
      if (node.data.search(pattern) === -1 || !rendered(node)) continue;
      for (const match of node.data.matchAll(pattern)) {{
        matches.push([node, match.index, match[0].length]);
      }}
    }}
  }}
  window.__omottyFind = {{
    matches,
    current: -1,
    step(direction) {{
      if (this.matches.length === 0) return;
      this.current = (this.current + direction + this.matches.length) % this.matches.length;
      const [node, at, length] = this.matches[this.current];
      const range = document.createRange();
      range.setStart(node, at);
      range.setEnd(node, at + length);
      const selection = getSelection();
      selection.removeAllRanges();
      selection.addRange(range);
      node.parentElement && node.parentElement.scrollIntoView({{ block: "center" }});
    }},
  }};
  window.__omottyFind.step(1);
  return matches.length;
}})()"#,
        needle = string_literal(text)
    )
}

/// Selects the match `direction` steps from the current one, wrapping around.
pub fn step(direction: i32) -> String {
    format!("window.__omottyFind && window.__omottyFind.step({direction})")
}

/// A function that answers whether a computed `white-space` shows every space as it is written.
macro_rules! keeps_spaces {
    () => {
        r#"((whiteSpace) => /^(pre|pre-wrap|break-spaces)$/.test(whiteSpace))"#
    };
}

/// A function that answers the text an input, a text area or an editable element holds.
macro_rules! text_of {
    () => {
        concat!(
            r#"((field) => {
  if (field.localName === "input" || field.localName === "textarea") return field.value;
  const keepsSpaces = "#,
            keeps_spaces!(),
            r#";
  // Asking for innerText would be simpler, but Servo runs the items of a list together there and makes two lines of an empty one.
  let text = "";
  let owesBreak = false;
  const add = (more) => {
    text += (owesBreak ? "\n" : "") + more;
    owesBreak = false;
  };
  const edge = () => {
    owesBreak ||= text !== "" && !text.endsWith("\n");
  };
  const styleOf = (element) => element.ownerDocument.defaultView.getComputedStyle(element);
  const whiteSpaceOf = (element) => styleOf(element).getPropertyValue("white-space");
  const walk = (parent) => {
    const whiteSpace = whiteSpaceOf(parent);
    for (const node of parent.childNodes) {
      if (node.nodeType === Node.TEXT_NODE) {
        let data = node.data;
        if (!keepsSpaces(whiteSpace)) {
          data = data.replace(whiteSpace === "pre-line" ? /[ \t\r\f]+/g : /[ \t\n\r\f]+/g, " ").replace(/ ?\n ?/g, "\n");
          if (owesBreak || text === "" || /[ \n]$/.test(text)) data = data.replace(/^ /, "");
        }
        if (data !== "") add(data);
      } else if (node.nodeType === Node.ELEMENT_NODE) {
        const display = styleOf(node).getPropertyValue("display");
        if (display === "none") continue;
        if (node.localName === "br") {
          add("\n");
          continue;
        }
        const block = !/^(inline|contents|ruby)/.test(display);
        if (block) edge();
        walk(node);
        if (block) edge();
      }
    }
  };
  walk(field);
  // A no-break space where a space would not show stands for that space, and one between two words was meant to be one.
  if (!keepsSpaces(whiteSpaceOf(field))) {
    text = text.replace(/[ \u00a0]{2,}|(?<=^|\t)\u00a0|\u00a0(?=\t|$)/gm, (spaces) => " ".repeat(spaces.length));
  }
  // The last break only ends the line before it, as the one that editors keep in an empty field does.
  return text.replace(/\n$/, "");
})"#
        )
    };
}

/// A function that answers whether a field is still on the page.
macro_rules! on_page {
    () => {
        r#"((field) => {
  // A field stays connected to the document of its frame when the frame is removed or shows another document, so the frames around it are asked too.
  const onPage = (element) => {
    const page = element.ownerDocument;
    if (!element.isConnected) return false;
    if (page === document) return true;
    const frame = page.defaultView && page.defaultView.frameElement;
    return !!frame && frame.contentDocument === page && onPage(frame);
  };
  return onPage(field);
})"#
    };
}

/// Answers the text of the field that holds the focus and keeps the field under the name it is called with, or answers `null` when nothing that can be edited as text holds it.
///
/// Without a field to answer for, the one kept before stays kept, since the text for it may still be on its way.
const READ_FIELD: &str = concat!(
    r#"(name) => {
  let field = "#,
    focused_element!(),
    r#"();
  if (!field) return null;
  if (field.localName === "input" || field.localName === "textarea") {
    // The types to accept are listed rather than those to refuse, because an input such as a number drops text that is no value for it.
    // A password must never be among them, since the text read ends up in a file.
    const types = ["text", "search", "url", "tel", "email", "textarea"];
    if (!types.includes(field.type) || field.readOnly || field.matches(":disabled")) return null;
  } else if (field.isContentEditable) {
    // What holds the focus can be a part of the text, such as a link in it.
    while (field.parentElement && field.parentElement.isContentEditable) field = field.parentElement;
  } else {
    return null;
  }
  const text = "#,
    text_of!(),
    r#"(field);
  window.__omottyField = { name, field, text };
  return text;
}"#
);

/// Asks for the text of the field that holds the focus, which is kept for the [`write_field`] of the same `name`.
///
/// The answer is for [`field_text`].
pub fn read_field(name: &str) -> String {
    format!("({READ_FIELD})({})", string_literal(name))
}

/// Takes note of whether the field [`read_field`] kept still holds the text that was read, for [`write_field`] and [`SETTLE_FIELD`].
///
/// To be run before the page gains or loses the focus, as a page may empty a field or tidy it up at that, which is no change the user made.
pub const NOTE_FIELD: &str = concat!(
    r#"(() => {
  const kept = window.__omottyField;
  if (kept && "#,
    on_page!(),
    r#"(kept.field)) kept.unchanged = "#,
    text_of!(),
    r#"(kept.field) === kept.text;
})()"#
);

/// Has the text that the page made of the field [`read_field`] kept count as the one that was read, unless [`NOTE_FIELD`] found another there before.
///
/// To be run once the page has lost the focus.
pub const SETTLE_FIELD: &str = concat!(
    r#"(() => {
  const kept = window.__omottyField;
  if (!kept || !kept.unchanged) return;
  kept.text = "#,
    text_of!(),
    r#"(kept.field);
  kept.unchanged = false;
})()"#
);

/// Puts the text it is called with in the field [`READ_FIELD`] kept under the name, which gains the focus when the last argument says so, and answers whether the field holds it now, or `"changed"` when the field holds neither the text that was read nor this one.
// Another document can have a field of its own there, and must learn neither the name nor the text from being asked for it.
// So the name is compared before the text is used, and this stays an arrow function: from within a property that is read here, a page can look up the arguments of a `function`.
const WRITE_FIELD: &str = concat!(
    r#"(name, text, focus) => {
  const kept = window.__omottyField;
  if (!kept || kept.name !== name) return false;
  const { field } = kept;
  const onPage = "#,
    on_page!(),
    r#";
  if (!onPage(field)) return false;
  const textOf = "#,
    text_of!(),
    r#";
  // A field of one line drops the breaks it is given, which would join the words around them.
  const value = field.localName === "input" ? text.replace(/\r\n|[\r\n]/g, " ") : text.replace(/\r\n?/g, "\n");
  if (!kept.unchanged) {
    // Asked once more, as a page may as well bring back at the focus what it had taken out of the field when the editor took it.
    const held = textOf(field);
    if (held !== kept.text && held !== value) return "changed";
  }
  if (focus) {
    // Focused before the text goes in rather than after, because a page may empty or replace a field that gains the focus.
    field.focus();
    if (!onPage(field)) return false;
  }
  const view = field.ownerDocument.defaultView;
  const inputType = "insertReplacementText";
  if (field.localName === "input" || field.localName === "textarea") {
    const { prototype } = field.localName === "input" ? view.HTMLInputElement : view.HTMLTextAreaElement;
    const before = field.value;
    // Assigning to the field itself could go through a property that a framework put there to track the value, which would then take the event for no change.
    const set = (value) => Object.getOwnPropertyDescriptor(prototype, "value").set.call(field, value);
    set(value);
    // The page may have made the field one for numbers, dates or colors meanwhile, which drops a text that is none of those, along with what it held.
    // One for addresses only takes spaces out of the text.
    const bare = (text) => text.replace(/\s+/g, "");
    if (bare(field.value) !== bare(value)) {
      set(before);
      return false;
    }
    // Compared after the field has made a text of its own kind of it, as one for an address drops the spaces around it.
    if (field.value === before) return true;
    field.dispatchEvent(new view.InputEvent("input", { bubbles: true, composed: true, inputType }));
    field.dispatchEvent(new view.Event("change", { bubbles: true }));
    // Compared with what it was rather than with the text, as a page may well bring the text into a form of its own.
    // A field that the page replaced at the event holds the text as well, but not where the user or the page would find it.
    return field.value !== before && onPage(field);
  }
  if (textOf(field) === value) return true;
  const selection = view.getSelection();
  const elsewhere = !focus && selection.rangeCount > 0 ? selection.getRangeAt(0).cloneRange() : null;
  const leaveSelection = () => {
    if (elsewhere && !field.contains(elsewhere.commonAncestorContainer)) {
      selection.removeAllRanges();
      selection.addRange(elsewhere);
    } else {
      selection.selectAllChildren(field);
      selection.collapseToEnd();
    }
  };
  selection.selectAllChildren(field);
  // The text goes as data rather than as the dataTransfer that is due for this kind of change, which Servo leaves out of the event.
  const change = { bubbles: true, composed: true, inputType, data: text };
  const before = field.innerHTML;
  // An editor that keeps the text itself cancels this and makes the change from what the event carries, but so does one that wants no change.
  if (!field.dispatchEvent(new view.InputEvent("beforeinput", { ...change, cancelable: true }))) {
    if (elsewhere) leaveSelection();
    return field.innerHTML !== before && onPage(field);
  }
  // A break at the very end shows no line of its own, so a last empty line takes one more.
  const lines = text.replace(/\n$/, "\n\n");
  if ("#,
    keeps_spaces!(),
    r#"(view.getComputedStyle(field).getPropertyValue("white-space"))) {
    field.innerText = lines;
  } else {
    // Written as browsers write what is typed there, as the page would show neither an indentation nor more than one space in a row.
    field.innerText = lines.replace(/(?<=^|\t) | (?=[ \t]|$)/gm, "\u00a0");
    for (const node of [...field.childNodes]) {
      if (node.nodeType !== Node.TEXT_NODE || !node.data.includes("\t")) continue;
      node.replaceWith(...node.data.split(/(\t+)/).filter((part) => part !== "").map((part) => {
        if (part[0] !== "\t") return part;
        const tabs = field.ownerDocument.createElement("span");
        tabs.style.whiteSpace = "pre";
        tabs.textContent = part;
        return tabs;
      }));
    }
  }
  leaveSelection();
  field.dispatchEvent(new view.InputEvent("input", change));
  return field.innerHTML !== before && onPage(field);
}"#
);

/// Puts `text` in the field [`read_field`] kept under `name`, telling the page of the change as if the user had made it, and gives the field the focus when `focus` is set.
///
/// The answer is for [`field_outcome`].
pub fn write_field(name: &str, text: &str, focus: bool) -> String {
    let (name, text) = (string_literal(name), string_literal(text));
    format!("({WRITE_FIELD})({name}, {text}, {focus})")
}

/// The text the script of [`read_field`] answered with, or `None` when there is no field to edit.
pub fn field_text(value: JSValue) -> Option<String> {
    match value {
        JSValue::String(text) => Some(text),
        _ => None,
    }
}

/// What the script of [`write_field`] answered became of the text.
///
/// An answer it never gives counts as a refusal, so that the text is not taken for written.
pub fn field_outcome(value: JSValue) -> FieldOutcome {
    match value {
        JSValue::Boolean(true) => FieldOutcome::Taken,
        JSValue::String(answer) if answer == "changed" => FieldOutcome::Changed,
        _ => FieldOutcome::Refused,
    }
}

/// The rectangles [`CLICKABLE`] answered with, in device pixels, given `scale` device pixels per CSS pixel.
///
/// Anything but a flat array of numbers finds nothing, and a trailing partial rectangle is dropped.
pub fn clickable_rects(value: JSValue, scale: f32) -> Vec<Rect> {
    let JSValue::Array(values) = value else {
        return Vec::new();
    };
    let numbers: Vec<f64> = values
        .into_iter()
        .filter_map(|value| match value {
            JSValue::Number(number) => Some(number * f64::from(scale)),
            _ => None,
        })
        .collect();
    numbers
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&[left, top, width, height]| Rect {
            left,
            top,
            width,
            height,
        })
        .collect()
}

/// `text` as a JavaScript string literal, with every character that could end or escape it written as a `\u` escape.
fn string_literal(text: &str) -> String {
    let mut literal = String::from("\"");
    for unit in text.encode_utf16() {
        match char::from_u32(u32::from(unit)) {
            Some(c) if c.is_alphanumeric() || c == ' ' => literal.push(c),
            _ => literal.push_str(&format!("\\u{unit:04x}")),
        }
    }
    literal.push('"');
    literal
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_words_stay_readable() {
        assert_eq!(string_literal("click me"), "\"click me\"");
    }

    #[test]
    fn quotes_backslashes_and_line_breaks_cannot_end_the_literal() {
        assert_eq!(
            string_literal("a\"b\\c\nd"),
            "\"a\\u0022b\\u005cc\\u000ad\""
        );
    }

    #[test]
    fn characters_outside_the_basic_plane_are_written_as_surrogate_pairs() {
        assert_eq!(string_literal("😀"), "\"\\ud83d\\ude00\"");
    }

    fn rect(left: f64, top: f64, width: f64, height: f64) -> Rect {
        Rect {
            left,
            top,
            width,
            height,
        }
    }

    #[test]
    fn a_flat_array_becomes_rectangles_scaled_to_device_pixels() {
        let value = JSValue::Array(
            [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0]
                .into_iter()
                .map(JSValue::Number)
                .collect(),
        );
        assert_eq!(
            clickable_rects(value, 2.0),
            vec![rect(2.0, 4.0, 6.0, 8.0), rect(10.0, 12.0, 14.0, 16.0)]
        );
    }

    #[test]
    fn a_trailing_partial_rectangle_is_dropped() {
        let value = JSValue::Array(
            [1.0, 2.0, 3.0, 4.0, 5.0]
                .into_iter()
                .map(JSValue::Number)
                .collect(),
        );
        assert_eq!(clickable_rects(value, 1.0), vec![rect(1.0, 2.0, 3.0, 4.0)]);
    }

    #[test]
    fn anything_but_an_array_finds_nothing() {
        assert_eq!(clickable_rects(JSValue::Null, 1.0), Vec::new());
    }

    #[test]
    fn an_empty_field_is_still_a_field() {
        assert_eq!(
            field_text(JSValue::String(String::new())),
            Some(String::new())
        );
    }

    #[test]
    fn anything_but_a_string_is_no_field() {
        for value in [JSValue::Null, JSValue::Undefined, JSValue::Number(1.0)] {
            assert_eq!(field_text(value.clone()), None, "{value:?}");
        }
    }

    #[test]
    fn the_text_to_write_reaches_the_script_as_a_literal() {
        let script = write_field("7f", "a\"b", true);
        assert!(script.ends_with("(\"7f\", \"a\\u0022b\", true)"));
    }

    #[test]
    fn a_field_that_changed_is_told_from_one_that_refused_the_text() {
        assert_eq!(
            field_outcome(JSValue::String("changed".to_owned())),
            FieldOutcome::Changed
        );
    }

    #[test]
    fn only_true_means_the_text_was_written() {
        assert_eq!(field_outcome(JSValue::Boolean(true)), FieldOutcome::Taken);
        for value in [
            JSValue::Boolean(false),
            JSValue::Null,
            JSValue::Undefined,
            JSValue::String("true".to_owned()),
        ] {
            assert_eq!(
                field_outcome(value.clone()),
                FieldOutcome::Refused,
                "{value:?}"
            );
        }
    }
}

//! The scripts omotty runs in a page on demand, for what only the page's own DOM can answer, and how their answers are read.

use omotty_core::domain::geometry::Rect;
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

/// Leaves whatever input holds the focus, so that keys reach omotty's commands again.
pub const BLUR: &str = "document.activeElement && document.activeElement.blur()";

/// Whether the focus is in an element the page made editable, which Servo does not report as it does inputs.
pub const EDITABLE_FOCUSED: &str =
    "!!(document.activeElement && document.activeElement.isContentEditable)";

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
}

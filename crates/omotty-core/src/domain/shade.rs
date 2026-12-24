//! Translucent shades that are seen on whatever they are laid over.

/// An opaque color, as gamma-encoded red, green and blue.
pub type Color = [u8; 3];

/// A translucent color, as gamma-encoded red, green and blue that were multiplied by the opacity after them.
pub type Shade = [u8; 4];

/// How much one of red, green and blue has to change for a shade to be seen.
const SEEN: u8 = 32;

/// The color of `behind` under `shade`.
pub fn over(behind: Color, shade: Shade) -> Color {
    let [r, g, b, alpha] = shade;
    let through = f32::from(u8::MAX - alpha) / f32::from(u8::MAX);
    let mix =
        |behind: u8, color: u8| color.saturating_add((f32::from(behind) * through).round() as u8);
    [mix(behind[0], r), mix(behind[1], g), mix(behind[2], b)]
}

/// `shade` to lay over `behind`, or black, gray or white as opaque as that where it would not be seen.
///
/// `ground` is what `behind` was before anything was laid over it, which the shaded cell has to be told from as well because the cells beside it may still show that.
pub fn seen(shade: Shade, behind: Color, ground: Color) -> Shade {
    let told_by = |shade: Shade| {
        let shaded = over(behind, shade);
        difference(shaded, behind).min(difference(shaded, ground))
    };
    if told_by(shade) >= SEEN {
        return shade;
    }
    let alpha = shade[3];
    // Gray for what lies between a middling ground and a light or dark shade on it, both of which black and white would come close to.
    [0, alpha / 2, alpha]
        .map(|level| [level, level, level, alpha])
        .into_iter()
        .max_by_key(|&other| told_by(other))
        .unwrap_or(shade)
}

/// How far `a` and `b` are apart in the one of red, green and blue that tells them best.
fn difference([r, g, b]: Color, other: Color) -> u8 {
    r.abs_diff(other[0])
        .max(g.abs_diff(other[1]))
        .max(b.abs_diff(other[2]))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: Color = [0xff; 3];
    const TEXT: Color = [0xd8, 0xde, 0xe9];
    const DARK: Color = [0x2e, 0x34, 0x40];

    /// `color` with `opacity` as the painter has it, which multiplies the two as light rather than as numbers.
    fn shade(color: Color, opacity: f32) -> Shade {
        let times = |c: u8| (f32::from(c) * opacity.powf(1.0 / 2.2)).round() as u8;
        let alpha = (opacity * 255.0).round() as u8;
        [times(color[0]), times(color[1]), times(color[2]), alpha]
    }

    fn differ(a: Color, b: Color) -> bool {
        difference(a, b) >= SEEN
    }

    /// Colors from all over the cube of red, green and blue.
    fn colors() -> impl Iterator<Item = Color> {
        let levels = [0, 0x40, 0x80, 0xff];
        levels.into_iter().flat_map(move |r| {
            levels
                .into_iter()
                .flat_map(move |g| levels.map(|b| [r, g, b]))
        })
    }

    #[test]
    fn a_shade_lets_what_is_behind_it_through_as_far_as_it_is_not_opaque() {
        assert_eq!(over([200, 100, 0], [50, 50, 50, 0x80]), [150, 100, 50]);
        assert_eq!(over([200, 100, 0], [1, 2, 3, 0xff]), [1, 2, 3]);
        assert_eq!(over(WHITE, [200, 0, 0, 0]), [255, 255, 255]);
    }

    #[test]
    fn a_shade_that_is_seen_stays_as_it_is() {
        let selection = shade(TEXT, 0.3);
        assert_eq!(seen(selection, DARK, DARK), selection);
    }

    #[test]
    fn a_shade_like_what_is_behind_it_becomes_black_or_white() {
        assert_eq!(seen([65, 67, 70, 77], TEXT, TEXT), [0, 0, 0, 77]);
        assert_eq!(seen([14, 16, 19, 77], DARK, DARK), [77; 4]);
    }

    #[test]
    fn the_cursor_is_told_from_the_cells_beside_it_whatever_the_colors_are() {
        for ground in colors() {
            for text in colors() {
                let selected = over(ground, seen(shade(text, 0.3), ground, ground));
                assert!(differ(selected, ground), "{text:?} on {ground:?}");
                for color in colors() {
                    for behind in [ground, selected] {
                        let cursor = over(behind, seen(shade(color, 0.5), behind, ground));
                        assert!(
                            differ(cursor, behind) && differ(cursor, ground),
                            "{color:?} over {behind:?} on {ground:?}"
                        );
                    }
                }
            }
        }
    }
}

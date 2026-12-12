//! Picking one of many targets on a page by typing the label shown over it.

/// The keys labels are made of: the home row, which the fingers rest on.
const HINT_CHARS: &str = "asdfghjkl";

/// One label per target, all of one length so that no label begins another.
pub fn labels(count: usize) -> Vec<String> {
    let chars: Vec<char> = HINT_CHARS.chars().collect();
    let mut length = 1;
    while chars.len().pow(length) < count {
        length += 1;
    }
    (0..count)
        .map(|index| {
            let mut rest = index;
            let mut label = vec![' '; length as usize];
            for slot in label.iter_mut().rev() {
                *slot = chars[rest % chars.len()];
                rest /= chars.len();
            }
            label.into_iter().collect()
        })
        .collect()
}

/// What typing one more key came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    /// Some labels still start with what was typed.
    Narrowed,
    /// What was typed is the label of the target at this index.
    Chosen(usize),
    /// No label starts with what was typed.
    Missed,
}

/// The labels of the targets on screen and what has been typed towards one.
#[derive(Debug, Clone)]
pub struct HintPicker {
    labels: Vec<String>,
    typed: String,
}

impl HintPicker {
    /// Labels `count` targets.
    pub fn new(count: usize) -> Self {
        Self {
            labels: labels(count),
            typed: String::new(),
        }
    }

    /// Takes one typed key.
    pub fn type_key(&mut self, key: char) -> Pick {
        self.typed.push(key);
        let mut left = self.visible();
        match (left.next(), left.next()) {
            (None, _) => Pick::Missed,
            (Some((index, label)), None) if label == self.typed => Pick::Chosen(index),
            _ => Pick::Narrowed,
        }
    }

    /// The labels still shown, with the index of their target.
    pub fn visible(&self) -> impl Iterator<Item = (usize, &str)> {
        self.labels
            .iter()
            .enumerate()
            .filter(|(_, label)| label.starts_with(&self.typed))
            .map(|(index, label)| (index, label.as_str()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn few_targets_get_one_key_each() {
        assert_eq!(labels(3), vec!["a", "s", "d"]);
    }

    #[test]
    fn more_targets_than_keys_get_labels_of_two_keys() {
        let labels = labels(10);
        assert_eq!(labels.len(), 10);
        assert!(labels.iter().all(|label| label.len() == 2));
        assert_eq!(labels[0], "aa");
        assert_eq!(labels[9], "sa");
    }

    #[test]
    fn typing_a_whole_label_chooses_its_target() {
        let mut picker = HintPicker::new(3);
        assert_eq!(picker.type_key('s'), Pick::Chosen(1));
    }

    #[test]
    fn typing_the_start_of_labels_narrows_them() {
        let mut picker = HintPicker::new(10);
        assert_eq!(picker.type_key('s'), Pick::Narrowed);
        assert_eq!(
            picker.visible().map(|(index, _)| index).collect::<Vec<_>>(),
            vec![9]
        );
        assert_eq!(picker.type_key('a'), Pick::Chosen(9));
    }

    #[test]
    fn a_key_no_label_starts_with_misses() {
        let mut picker = HintPicker::new(3);
        assert_eq!(picker.type_key('z'), Pick::Missed);
    }
}

//! The names a page keeps its fields under.

use std::cell::RefCell;

use omotty_core::port::pages::FieldRequest;
use rustls::crypto::aws_lc_rs;

/// The name of the field a page was asked for last, which no other document can guess.
#[derive(Debug, Default)]
pub struct FieldNames(RefCell<Option<(FieldRequest, String)>>);

impl FieldNames {
    /// Makes a name for the field read for `request`, which takes the place of the one before, or nothing when the system has no random bytes to give.
    // The number of the request would not do as a name, because any page can work out which one comes next.
    // A hash of it with the random keys of the standard library would spare keeping the name, but nobody promises that such a hash cannot be foreseen.
    pub fn make(&self, request: FieldRequest) -> Option<String> {
        let mut bytes = [0; 16];
        let filled = aws_lc_rs::default_provider().secure_random.fill(&mut bytes);
        let name = filled
            .ok()
            .map(|()| format!("{:032x}", u128::from_ne_bytes(bytes)));
        *self.0.borrow_mut() = name.clone().map(|name| (request, name));
        name
    }

    /// The name of the field read for `request`, unless another was read since.
    pub fn of(&self, request: FieldRequest) -> Option<String> {
        let last = self.0.borrow();
        let (read_for, name) = last.as_ref()?;
        (*read_for == request).then(|| name.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_is_found_again_under_the_name_it_was_read_with() {
        let names = FieldNames::default();
        let request = FieldRequest::default();
        assert_eq!(names.of(request), None);
        let name = names.make(request);
        assert!(name.is_some());
        assert_eq!(names.of(request), name);
    }

    #[test]
    fn no_name_tells_another_one_even_for_the_same_request() {
        let request = FieldRequest::default();
        let names = FieldNames::default();
        let first = names.make(request).unwrap();
        let again = names.make(request).unwrap();
        let of_another_page = FieldNames::default().make(request).unwrap();
        assert_ne!(first, again);
        assert_ne!(first, of_another_page);
        assert_ne!(again, of_another_page);
    }
}

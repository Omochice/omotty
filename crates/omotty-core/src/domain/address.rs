//! Reading what the user typed as somewhere to go, the way a browser's address bar does.

use url::{Host, Url};

/// Turns an address the user gave, such as `localhost:3000` or `example.com`, into the URL to load.
///
/// Returns `None` when there is nothing to load.
pub fn resolve(input: &str) -> Option<Url> {
    let input = input.trim();
    if input.is_empty() {
        return None;
    }
    if has_scheme(input) {
        return Url::parse(input).ok().or_else(|| search(input));
    }
    if input.chars().any(char::is_whitespace) {
        return search(input);
    }
    let Ok(url) = Url::parse(&format!("https://{input}")) else {
        return search(input);
    };
    let local = match url.host() {
        Some(Host::Domain("localhost")) => true,
        Some(Host::Domain(domain)) if !domain.contains('.') => return search(input),
        Some(Host::Domain(_)) | None => false,
        Some(Host::Ipv4(_) | Host::Ipv6(_)) => true,
    };
    if local {
        // Switching the scheme of the https parse instead would lose a typed `:443`, which that parse already dropped as its default port.
        return Url::parse(&format!("http://{input}")).ok();
    }
    Some(url)
}

/// Whether `input` begins with a scheme, rather than holding an address with one further in, as a link back to another page does.
fn has_scheme(input: &str) -> bool {
    input.split_once("://").is_some_and(|(scheme, _)| {
        scheme.starts_with(|first: char| first.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    })
}

/// Whether `url` leads to the web, rather than to a file, to another application or to what a page wrote itself.
pub fn is_web(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
}

fn search(query: &str) -> Option<Url> {
    Url::parse_with_params("https://duckduckgo.com/", [("q", query)]).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolved(input: &str) -> Option<String> {
        resolve(input).map(String::from)
    }

    #[test]
    fn only_http_addresses_lead_to_the_web() {
        for (address, web) in [
            ("https://example.test/a?b=c", true),
            ("http://localhost:8000/", true),
            ("file:///Applications/Calculator.app", false),
            ("data:text/html,hello", false),
            ("about:blank", false),
            ("ssh://example.test/", false),
        ] {
            assert_eq!(is_web(&Url::parse(address).unwrap()), web, "{address}");
        }
    }

    #[test]
    fn an_address_with_a_scheme_loads_as_typed() {
        assert_eq!(
            resolved("https://example.com/a?b=c"),
            Some("https://example.com/a?b=c".to_owned())
        );
    }

    #[test]
    fn a_bare_host_loads_over_https() {
        assert_eq!(
            resolved("example.com/docs"),
            Some("https://example.com/docs".to_owned())
        );
    }

    #[test]
    fn localhost_and_ip_addresses_load_over_http() {
        assert_eq!(
            resolved("localhost:8080/app"),
            Some("http://localhost:8080/app".to_owned())
        );
        assert_eq!(
            resolved("127.0.0.1:3000"),
            Some("http://127.0.0.1:3000/".to_owned())
        );
    }

    #[test]
    fn a_local_address_keeps_the_port_https_would_have_implied() {
        assert_eq!(
            resolved("localhost:443"),
            Some("http://localhost:443/".to_owned())
        );
        assert_eq!(
            resolved("127.0.0.1:443"),
            Some("http://127.0.0.1:443/".to_owned())
        );
    }

    #[test]
    fn text_that_is_not_an_address_becomes_a_search() {
        assert_eq!(
            resolved("servo gpui embed"),
            Some("https://duckduckgo.com/?q=servo+gpui+embed".to_owned())
        );
        assert_eq!(
            resolved("rust"),
            Some("https://duckduckgo.com/?q=rust".to_owned())
        );
    }

    #[test]
    fn text_quoting_an_address_inside_it_becomes_a_search() {
        assert_eq!(
            resolved("how https://example.com works"),
            Some("https://duckduckgo.com/?q=how+https%3A%2F%2Fexample.com+works".to_owned())
        );
    }

    #[test]
    fn an_address_within_an_address_does_not_give_it_a_scheme() {
        assert_eq!(
            resolved("localhost:3000/login?next=https://example.com/"),
            Some("http://localhost:3000/login?next=https://example.com/".to_owned())
        );
        assert_eq!(
            resolved("example.com/?u=https://example.org/"),
            Some("https://example.com/?u=https://example.org/".to_owned())
        );
    }

    #[test]
    fn surrounding_whitespace_is_ignored_and_empty_input_loads_nothing() {
        assert_eq!(
            resolved("  example.com \n"),
            Some("https://example.com/".to_owned())
        );
        assert_eq!(resolved(" \t "), None);
    }
}

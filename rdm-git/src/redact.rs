//! Taking credentials out of remote URLs, and out of what `git` prints about
//! them: the one place rdm does it.
//!
//! A remote's URL may hold a token: as its user, its password, or a value of
//! its query. git leaves some of that out of some of its messages, and a
//! remote or a hook may print any of it back. So a URL is shown only as
//! [`redact_url`] leaves it, and the text of a command that spoke to a remote
//! only as [`Redactor::clean`] leaves it.
//!
//! It errs on the side of hiding: a very short secret can garble a message,
//! and an `@` in the path of a URL hides what precedes it. The arguments of a
//! running `git`, which other programs of the machine can see, are out of
//! reach.

use percent_encoding::percent_decode_str;

/// What stands in for a secret found in a text.
const HIDDEN: &str = "***";

/// `url` without what may be a credential.
///
/// For a URL with a scheme that is everything up to the last `@` before the
/// query, the query and the fragment; for the short ssh form,
/// `user@host:path`, the user. A path on this machine stays as it is.
///
/// # Examples
///
/// ```
/// use rdm_git::redact::redact_url;
///
/// let url = "https://x-access-token:secret@example.com/plan.git?key=secret";
/// assert_eq!(redact_url(url), "https://example.com/plan.git");
/// assert_eq!(redact_url("git@example.com:me/plan.git"), "example.com:me/plan.git");
/// assert_eq!(redact_url("/srv/plan.git"), "/srv/plan.git");
/// ```
#[must_use]
pub fn redact_url(url: &str) -> String {
    let parts = Parts::of(url);
    format!("{}{}", parts.scheme, parts.location)
}

/// A URL, taken apart at what may be secret.
struct Parts<'a> {
    /// The scheme with its `://`; empty for a URL without one.
    scheme: &'a str,
    /// Everything before the host.
    user_info: Option<&'a str>,
    /// The host and the path.
    location: &'a str,
    query: Option<&'a str>,
    fragment: Option<&'a str>,
}

impl<'a> Parts<'a> {
    fn of(url: &'a str) -> Parts<'a> {
        let Some(scheme_end) = url.find("://") else {
            // `user@host:path`: the first `/` ends what may be a host, and
            // a path with an `@` but no `:` after it is a local one.
            let head = &url[..url.find('/').unwrap_or(url.len())];
            let user_end = head
                .rfind(':')
                .and_then(|colon| head[..colon].rfind('@'))
                .map(|at| at + 1);
            let (user, location) = url.split_at(user_end.unwrap_or(0));
            return Parts {
                scheme: "",
                user_info: user.strip_suffix('@'),
                location,
                query: None,
                fragment: None,
            };
        };
        let (scheme, rest) = url.split_at(scheme_end + "://".len());
        // An unescaped `?`, `#` or `/` in a token must not end it: with an
        // `@` after it, and no `/` before it, it is no query's.
        let query_at = |text: &str| text.find(['?', '#']).unwrap_or(text.len());
        let before_query = &rest[..query_at(rest)];
        let at = before_query.rfind('@').or_else(|| {
            (!before_query.contains('/'))
                .then(|| rest.rfind('@'))
                .flatten()
        });
        let (user_info, rest) = match at {
            Some(at) => (Some(&rest[..at]), &rest[at + 1..]),
            None => (None, rest),
        };
        let (location, tail) = rest.split_at(query_at(rest));
        let (query, fragment) = match tail.split_once('#') {
            Some((query, fragment)) => (query, Some(fragment)),
            None => (tail, None),
        };
        Parts {
            scheme,
            user_info,
            location,
            query: query.strip_prefix('?'),
            fragment,
        }
    }

    /// The parts that are, or may be, a credential by themselves.
    fn secrets(&self) -> Vec<&'a str> {
        let mut found = Vec::new();
        if let Some(user_info) = self.user_info {
            let (user, password) = match user_info.split_once(':') {
                Some((user, password)) => (user, password),
                None => (user_info, ""),
            };
            found.push(password);
            // A user that stands alone in a web address is a token, and so
            // is one with the password that only says so.
            let scheme = self.scheme.to_ascii_lowercase();
            let web = scheme.ends_with("http://") || scheme.ends_with("https://");
            if web && matches!(password, "" | "x-oauth-basic") {
                found.push(user);
            }
        }
        for pair in self.query.unwrap_or_default().split('&') {
            found.push(pair.split_once('=').map_or(pair, |(_, value)| value));
        }
        found.extend(self.fragment);
        found.retain(|secret| !secret.is_empty());
        found
    }
}

/// Takes the credentials of a set of URLs out of text.
#[derive(Debug, Clone, Default)]
pub struct Redactor {
    /// Each URL with a credential, and what to show for it, longest first.
    urls: Vec<(String, String)>,
    /// Each credential, as written and percent-decoded, longest first.
    secrets: Vec<String>,
}

impl Redactor {
    /// One that knows the credentials of `urls`.
    #[must_use]
    pub fn new<'a>(urls: impl IntoIterator<Item = &'a str>) -> Redactor {
        let mut found = Redactor::default();
        for url in urls {
            let shown = redact_url(url);
            if shown != url {
                found.urls.push((url.to_string(), shown));
            }
            for secret in Parts::of(url).secrets() {
                found.secrets.push(secret.to_string());
                let decoded = percent_decode_str(secret).decode_utf8_lossy();
                if decoded != secret {
                    found.secrets.push(decoded.into_owned());
                }
            }
        }
        // A longer one may hold a shorter one.
        found
            .urls
            .sort_by_key(|(url, _)| std::cmp::Reverse(url.len()));
        found.urls.dedup();
        found
            .secrets
            .sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        found.secrets.dedup();
        found
    }

    /// One that knows the credentials of every remote `repo` has configured,
    /// for fetching and for pushing, as written and as `insteadOf` and
    /// `pushInsteadOf` rewrite them.
    #[must_use]
    pub fn for_repo(repo: &gix::Repository) -> Redactor {
        Self::for_config(repo.config_snapshot().plumbing(), &[])
    }

    /// One for a repository that is still to be made from `url`: it knows
    /// that URL and what the user's own git configuration makes of it.
    #[must_use]
    pub fn for_clone(url: &str) -> Redactor {
        match gix::config::File::from_globals() {
            Ok(config) => Self::for_config(&config, &[url]),
            // git reports a configuration it cannot read itself.
            Err(_) => Self::new([url]),
        }
    }

    fn for_config(config: &gix::config::File, urls: &[&str]) -> Redactor {
        let mut urls: Vec<String> = urls.iter().map(ToString::to_string).collect();
        for remote in config.sections_by_name("remote").into_iter().flatten() {
            for key in ["url", "pushurl"] {
                urls.extend(remote.values(key).iter().map(ToString::to_string));
            }
        }
        let mut rewrites: Vec<(String, String)> = Vec::new();
        for section in config.sections_by_name("url").into_iter().flatten() {
            let Some(base) = section.header().subsection_name() else {
                continue;
            };
            for key in ["insteadof", "pushinsteadof"] {
                for prefix in section.values(key) {
                    rewrites.push((prefix.to_string(), base.to_string()));
                }
            }
        }
        let rewritten: Vec<String> = urls
            .iter()
            .flat_map(|url| {
                rewrites.iter().filter_map(move |(prefix, base)| {
                    let rest = url.strip_prefix(prefix.as_str())?;
                    Some(format!("{base}{rest}"))
                })
            })
            .collect();
        let bases = rewrites.iter().map(|(_, base)| base);
        Self::new(
            urls.iter()
                .chain(&rewritten)
                .chain(bases)
                .map(String::as_str),
        )
    }

    /// `text` without the credentials this knows, and with every URL that
    /// has a scheme, known or not, as [`redact_url`] leaves it.
    #[must_use]
    pub fn clean(&self, text: &str) -> String {
        let mut text = text.to_string();
        for (url, shown) in &self.urls {
            text = text.replace(url.as_str(), shown);
        }
        for secret in &self.secrets {
            text = text.replace(secret.as_str(), HIDDEN);
        }
        clean_urls(&text)
    }
}

/// `text` with every URL that has a scheme as [`redact_url`] leaves it. A URL
/// ends at a space, a quote or an angle bracket.
fn clean_urls(text: &str) -> String {
    let mut cleaned = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        let start = at + "://".len();
        let end = rest[start..]
            .find(|c: char| {
                c.is_whitespace() || c.is_control() || matches!(c, '\'' | '"' | '`' | '<' | '>')
            })
            .map_or(rest.len(), |len| start + len);
        cleaned.push_str(&rest[..at]);
        cleaned.push_str(&redact_url(&rest[at..end]));
        rest = &rest[end..];
    }
    cleaned.push_str(rest);
    cleaned
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_url_is_shown_without_what_may_be_a_credential() {
        for (url, shown) in [
            ("https://host/x.git", "https://host/x.git"),
            ("https://TOKEN@host/x.git", "https://host/x.git"),
            ("https://user:TOKEN@host/x.git", "https://host/x.git"),
            ("https://user:TO/K@EN@host/x.git", "https://host/x.git"),
            ("https://TO?K#EN@host/x.git", "https://host/x.git"),
            ("https://host/x.git?key=TOKEN", "https://host/x.git"),
            ("https://host/x.git#TOKEN", "https://host/x.git"),
            ("https://u@host/x.git?k=a@b#c", "https://host/x.git"),
            ("https://host:8443/x.git", "https://host:8443/x.git"),
            ("ssh://git:TOKEN@host:22/x.git", "ssh://host:22/x.git"),
            ("helper::https://TOKEN@host/x", "helper::https://host/x"),
            ("git@host:me/x.git", "host:me/x.git"),
            ("user:TOKEN@host:me/x.git", "host:me/x.git"),
            ("host:me/x@2.git", "host:me/x@2.git"),
            ("/srv/me@work/x.git", "/srv/me@work/x.git"),
            ("../x.git", "../x.git"),
            ("me@work/x.git", "me@work/x.git"),
            ("file:///srv/x.git", "file:///srv/x.git"),
            ("", ""),
        ] {
            assert_eq!(redact_url(url), shown, "{url}");
        }
    }

    /// What git and a hook may print of each form of URL: as configured, as
    /// git shortens it, and each secret by itself.
    #[test]
    fn no_form_of_a_url_leaves_its_token_in_a_message() {
        for (url, secrets) in [
            ("https://T0K3N@host/x.git", &["T0K3N"] as &[&str]),
            ("https://T0K3N:@host/x.git", &["T0K3N"]),
            ("https://T0K3N:x-oauth-basic@host/x.git", &["T0K3N"]),
            ("https://user:T0K3N@host/x.git", &["T0K3N"]),
            (
                "https://user:T0K3N@host/x.git?key=S3CR3T",
                &["T0K3N", "S3CR3T"],
            ),
            ("http://host/x.git?key=S3CR3T", &["S3CR3T"]),
            ("http://host/x.git?S3CR3T", &["S3CR3T"]),
            (
                "http://host/x.git?a=T0K3N&key=S3CR3T#T0K3N",
                &["T0K3N", "S3CR3T"],
            ),
            (
                "https://user:a%2FT0K3N@host/x.git",
                &["a%2FT0K3N", "a/T0K3N"],
            ),
            ("https://user:a/T0K3N@host/x.git", &["a/T0K3N"]),
            ("https://user:a'T0K3N@host/x.git", &["a'T0K3N"]),
            ("ssh://git:T0K3N@host/x.git", &["T0K3N"]),
        ] {
            let redactor = Redactor::new([url]);
            let (scheme, rest) = url.split_once("://").unwrap();
            let mut texts = vec![
                format!("fatal: unable to access '{url}/': Could not resolve host: host"),
                format!("fatal: unable to access '{scheme}://host/x.git?key=S3CR3T/': no"),
                format!("From {url}\n * branch main -> FETCH_HEAD"),
                format!("remote: got {rest}"),
            ];
            for secret in secrets {
                texts.push(format!(
                    "could not read Password for '{scheme}://{secret}@host'"
                ));
                texts.push(format!("remote: got {secret}, and ({secret})"));
                texts.push(format!("redirected to {scheme}://other/x?again={secret}"));
            }
            for text in texts {
                let cleaned = redactor.clean(&text);
                assert!(
                    !cleaned.contains("T0K3N") && !cleaned.contains("S3CR3T"),
                    "{url}: {text} -> {cleaned}"
                );
            }
        }
    }

    #[test]
    fn the_rest_of_a_message_is_kept() {
        let redactor = Redactor::new(["https://T0K3N@host/x.git", "/srv/plan.git"]);
        assert_eq!(
            redactor.clean("fatal: '/srv/plan.git' does not appear to be a git repository\nbye"),
            "fatal: '/srv/plan.git' does not appear to be a git repository\nbye"
        );
        assert_eq!(
            redactor.clean("unable to access 'https://T0K3N@host/x.git/': no route"),
            "unable to access 'https://host/x.git/': no route"
        );
        assert_eq!(redactor.clean("a http:// b"), "a http:// b");
    }

    #[test]
    fn the_configured_urls_are_known_as_written_and_rewritten() {
        let dir = tempfile::TempDir::new().unwrap();
        crate::git_test_support::git(dir.path(), &["init", "-q"]);
        let config = dir.path().join(".git/config");
        let mut text = std::fs::read_to_string(&config).unwrap();
        text.push_str(
            "[remote \"a\"]\n\turl = https://FETCH1@host/a\n\tpushurl = https://u:PUSH22@host/a\n\
             [remote \"b\"]\n\turl = short:b?key=QUERY3\n\
             [url \"https://u:BASE44@host/\"]\n\tinsteadOf = short:\n",
        );
        std::fs::write(&config, text).unwrap();
        let redactor = Redactor::for_repo(&gix::open(dir.path()).unwrap());
        let cleaned = redactor
            .clean("FETCH1 PUSH22 QUERY3 BASE44 'https://u:BASE44@host/b?key=QUERY3/' the rest");
        assert_eq!(cleaned, "*** *** *** *** 'https://host/b/' the rest");
    }
}

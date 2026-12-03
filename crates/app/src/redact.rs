//! Hides secrets and personal data in traffic before it leaves the app for an AI
//! assistant. The window still shows everything: the data stays on this computer.
//!
//! A hidden value becomes a placeholder such as `[hidden:token:7f3a2c]`. The same
//! value always gets the same placeholder, so the assistant can still see that two
//! requests share a token, and a placeholder sent back (in an edit at a
//! breakpoint) is turned back into the real value.

use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::HashSet;
use std::hash::{BuildHasher, RandomState};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::Value;

/// Placeholders remembered for turning back into values.
const REMEMBERED: usize = 20_000;

const SECRET_HEADERS: [&str; 12] = [
    "authorization",
    "proxy-authorization",
    "cookie",
    "set-cookie",
    "x-api-key",
    "api-key",
    "x-auth-token",
    "x-access-token",
    "x-csrf-token",
    "x-xsrf-token",
    "x-amz-security-token",
    "x-goog-api-key",
];

/// Parts of a key or header name (lower case, without `-` and `_`) that mark secrets.
const SECRET_WORDS: [&str; 16] = [
    "password",
    "passwd",
    "secret",
    "token",
    "apikey",
    "otp",
    "cvv",
    "cvc",
    "cardnumber",
    "ssn",
    "nationalid",
    "citizenid",
    "passport",
    "privatekey",
    "sessionid",
    "signature",
];

/// Personal data recognised by key name.
const PERSONAL_WORDS: [&str; 9] = [
    "phone",
    "mobile",
    "msisdn",
    "telephone",
    "firstname",
    "lastname",
    "fullname",
    "birth",
    "address",
];

const SECRET_QUERY_KEYS: [&str; 8] = [
    "code", "state", "key", "sig", "auth", "pin", "pwd", "session",
];

pub struct Redactor {
    on: AtomicBool,
    seen: Mutex<HashMap<String, String>>,
    /// A random key for this run, so a placeholder cannot be matched against a
    /// guessed value (a 6-digit code, say) by hashing candidates.
    key: RandomState,
}

impl Default for Redactor {
    fn default() -> Self {
        Self {
            on: AtomicBool::new(true),
            seen: Mutex::default(),
            key: RandomState::new(),
        }
    }
}

thread_local! {
    /// Placeholders made while [`Redactor::made_by`] runs on this thread.
    static MADE: RefCell<Option<HashSet<String>>> = const { RefCell::new(None) };
}

impl Redactor {
    pub fn is_on(&self) -> bool {
        self.on.load(Ordering::Relaxed)
    }

    pub fn set_on(&self, on: bool) {
        self.on.store(on, Ordering::Relaxed);
    }

    fn hide(&self, kind: &str, value: &str) -> String {
        let hash = self.key.hash_one(value);
        let placeholder = format!("[hidden:{kind}:{:06x}]", hash & 0xff_ffff);
        MADE.with(|m| {
            if let Some(made) = m.borrow_mut().as_mut() {
                made.insert(placeholder.clone());
            }
        });
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        if seen.len() >= REMEMBERED {
            seen.clear();
        }
        seen.insert(placeholder.clone(), value.to_owned());
        placeholder
    }

    /// A header value as the assistant may see it.
    pub fn header(&self, name: &str, value: &str) -> String {
        if !self.is_on() {
            return value.to_owned();
        }
        let lower = name.to_ascii_lowercase();
        match lower.as_str() {
            "authorization" | "proxy-authorization" => {
                let (scheme, credentials) = value.split_once(' ').unwrap_or(("", value));
                let hidden = self.secret(credentials.trim());
                if scheme.is_empty() {
                    hidden
                } else {
                    format!("{scheme} {hidden}")
                }
            }
            "cookie" => value
                .split(';')
                .map(|pair| match pair.split_once('=') {
                    Some((k, v)) => format!("{}={}", k.trim(), self.hide("cookie", v.trim())),
                    None => pair.trim().to_owned(),
                })
                .collect::<Vec<_>>()
                .join("; "),
            "set-cookie" => {
                let (first, attributes) = value.split_once(';').unwrap_or((value, ""));
                let first = match first.split_once('=') {
                    Some((k, v)) => format!("{}={}", k.trim(), self.hide("cookie", v.trim())),
                    None => first.to_owned(),
                };
                if attributes.is_empty() {
                    first
                } else {
                    format!("{first};{attributes}")
                }
            }
            _ if SECRET_HEADERS.contains(&lower.as_str()) || is_secret_key(&lower) => {
                self.secret(value)
            }
            _ => self.patterns(value),
        }
    }

    /// A secret value; a JWT keeps the claims that help debugging (expiry, issuer,
    /// audience, scope) next to its placeholder.
    fn secret(&self, value: &str) -> String {
        if value.is_empty() {
            return String::new();
        }
        match jwt_claims(value) {
            Some(claims) if !claims.is_empty() => {
                format!("{} {claims}", self.hide("jwt", value))
            }
            Some(_) => self.hide("jwt", value),
            None => self.hide("token", value),
        }
    }

    /// A URL with secret query values and any user:password hidden.
    pub fn url(&self, url: &str) -> String {
        if !self.is_on() {
            return url.to_owned();
        }
        let (base, query) = match url.split_once('?') {
            Some((b, q)) => (b, Some(q)),
            None => (url, None),
        };
        let base = match base.split_once("://") {
            Some((scheme, rest)) => {
                let end = rest.find('/').unwrap_or(rest.len());
                match rest[..end].rsplit_once('@') {
                    Some((user, host)) => format!(
                        "{scheme}://{}@{host}{}",
                        self.hide("login", user),
                        &rest[end..]
                    ),
                    None => base.to_owned(),
                }
            }
            None => base.to_owned(),
        };
        match query {
            Some(q) => format!("{base}?{}", self.form(q)),
            None => base,
        }
    }

    /// `a=1&token=x` with secret values hidden.
    fn form(&self, text: &str) -> String {
        text.split('&')
            .map(|pair| match pair.split_once('=') {
                Some((k, v)) => {
                    let key = k.to_ascii_lowercase();
                    if is_secret_key(&key) || SECRET_QUERY_KEYS.contains(&key.as_str()) {
                        format!("{k}={}", self.secret(v))
                    } else if is_personal_key(&key) {
                        format!("{k}={}", self.hide("personal", v))
                    } else {
                        format!("{k}={}", self.patterns(v))
                    }
                }
                None => pair.to_owned(),
            })
            .collect::<Vec<_>>()
            .join("&")
    }

    /// A body as text. JSON is read as JSON; form posts by field; anything else
    /// is searched for things that look like tokens, e-mail addresses or card numbers.
    pub fn body(&self, text: &str, content_type: Option<&str>) -> String {
        if !self.is_on() || text.is_empty() {
            return text.to_owned();
        }
        let ct = content_type.unwrap_or_default().to_ascii_lowercase();
        if let Ok(mut json) = serde_json::from_str::<Value>(text) {
            self.json(&mut json);
            let pretty = text.trim_start().starts_with(['{', '[']) && text.contains('\n');
            return if pretty {
                serde_json::to_string_pretty(&json)
            } else {
                serde_json::to_string(&json)
            }
            .unwrap_or_default();
        }
        if ct.contains("x-www-form-urlencoded") {
            return self.form(text.trim());
        }
        self.patterns(text)
    }

    fn json(&self, v: &mut Value) {
        match v {
            Value::Object(map) => {
                for (k, child) in map.iter_mut() {
                    let key = k.to_ascii_lowercase();
                    if is_secret_key(&key) || key == "pin" || key == "authorization" {
                        self.json_leaves(child, "secret");
                    } else if is_personal_key(&key) {
                        self.json_leaves(child, "personal");
                    } else {
                        self.json(child);
                    }
                }
            }
            Value::Array(items) => items.iter_mut().for_each(|i| self.json(i)),
            Value::String(s) => *s = self.patterns(s),
            _ => {}
        }
    }

    /// Hides every string and number under a secret key.
    fn json_leaves(&self, v: &mut Value, kind: &str) {
        match v {
            Value::String(s) if !s.is_empty() => {
                *s = if kind == "secret" {
                    self.secret(s)
                } else {
                    self.hide(kind, s)
                }
            }
            Value::Number(n) => *v = Value::String(self.hide(kind, &n.to_string())),
            Value::Object(map) => map.values_mut().for_each(|c| self.json_leaves(c, kind)),
            Value::Array(items) => items.iter_mut().for_each(|c| self.json_leaves(c, kind)),
            _ => {}
        }
    }

    /// Free text: JWTs, `Bearer` tokens, e-mail addresses, card numbers.
    fn patterns(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while !rest.is_empty() {
            let start = rest
                .find(|c: char| c.is_ascii_alphanumeric())
                .unwrap_or(rest.len());
            out.push_str(&rest[..start]);
            rest = &rest[start..];
            if rest.is_empty() {
                break;
            }
            let end = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || "-_.@+=/".contains(c)))
                .unwrap_or(rest.len());
            let word = &rest[..end];
            let word = word.trim_end_matches(['.', '=']);
            let word = if word.is_empty() { &rest[..end] } else { word };
            out.push_str(&self.word(word));
            rest = &rest[word.len()..];
        }
        out
    }

    fn word(&self, w: &str) -> String {
        if jwt_claims(w).is_some() {
            return self.secret(w);
        }
        if let Some((local, domain)) = w.split_once('@')
            && !local.is_empty()
            && domain.contains('.')
            && !domain.starts_with('.')
            && !domain.contains('@')
            && local
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c))
        {
            return self.hide("email", w);
        }
        let digits: Vec<u32> = w.chars().filter_map(|c| c.to_digit(10)).collect();
        if (13..=19).contains(&digits.len())
            && w.chars().all(|c| c.is_ascii_digit() || c == '-')
            && luhn(&digits)
        {
            return self.hide("card", w);
        }
        w.to_owned()
    }

    /// Runs `f` and returns the placeholders this redactor made while it ran
    /// (text that merely looks like a placeholder is not among them).
    pub fn made_by<T>(f: impl FnOnce() -> T) -> (T, HashSet<String>) {
        let outer = MADE.with(|m| m.borrow_mut().replace(HashSet::new()));
        let value = f();
        let made = MADE.with(|m| std::mem::replace(&mut *m.borrow_mut(), outer));
        (value, made.unwrap_or_default())
    }

    /// Puts the real values back where the assistant sent placeholders, for the
    /// placeholders in `allowed` only (those it was shown in the same message), so
    /// a secret from one request cannot be copied into another.
    pub fn restore(&self, text: &str, allowed: &HashSet<String>) -> String {
        if !text.contains("[hidden:") {
            return text.to_owned();
        }
        let seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(start) = rest.find("[hidden:") {
            out.push_str(&rest[..start]);
            let after = &rest[start..];
            let Some(end) = after.find(']') else {
                out.push_str(after);
                return out;
            };
            let placeholder = &after[..=end];
            match seen
                .get(placeholder)
                .filter(|_| allowed.contains(placeholder))
            {
                Some(original) => {
                    out.push_str(original);
                    rest = &after[end + 1..];
                    // A JWT's claims follow its placeholder; they were never part of the value.
                    if let Some(claims) = rest.strip_prefix(" (")
                        && let Some(close) = claims.find(')')
                    {
                        rest = &claims[close + 1..];
                    }
                }
                None => {
                    out.push_str(placeholder);
                    rest = &after[end + 1..];
                }
            }
        }
        out.push_str(rest);
        out
    }
}

fn squash(key: &str) -> String {
    key.chars()
        .filter(|c| !matches!(c, '-' | '_' | '.' | ' '))
        .collect::<String>()
        .to_ascii_lowercase()
}

fn is_secret_key(key: &str) -> bool {
    let k = squash(key);
    SECRET_WORDS.iter().any(|w| k.contains(w))
}

fn is_personal_key(key: &str) -> bool {
    let k = squash(key);
    PERSONAL_WORDS.iter().any(|w| k.contains(w)) || k == "email" || k.ends_with("email")
}

/// The readable claims of a JWT, `(exp=… iss=…)`, or `None` if `s` is not one.
fn jwt_claims(s: &str) -> Option<String> {
    let mut parts = s.split('.');
    let (header, payload, signature) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || !header.starts_with("eyJ") || signature.is_empty() {
        return None;
    }
    let decoded = base64url(payload)?;
    let claims: Value = serde_json::from_slice(&decoded).ok()?;
    let shown: Vec<String> = ["exp", "iat", "iss", "aud", "scope"]
        .iter()
        .filter_map(|k| {
            let v = claims.get(*k)?;
            let text = match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            (text.len() <= 120).then(|| format!("{k}={text}"))
        })
        .collect();
    Some(if shown.is_empty() {
        String::new()
    } else {
        format!("({})", shown.join(" "))
    })
}

fn base64url(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            b'=' => break,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

fn luhn(digits: &[u32]) -> bool {
    let sum: u32 = digits
        .iter()
        .rev()
        .enumerate()
        .map(|(i, &d)| {
            if i % 2 == 1 {
                let d2 = d * 2;
                if d2 > 9 { d2 - 9 } else { d2 }
            } else {
                d
            }
        })
        .sum();
    sum.is_multiple_of(10)
}

#[cfg(test)]
mod tests {
    use super::*;

    // {"alg":"HS256"}.{"sub":"42","exp":1767225600,"iss":"auth.example.com"}.sig
    const JWT: &str = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiI0MiIsImV4cCI6MTc2NzIyNTYwMCwiaXNzIjoiYXV0aC5leGFtcGxlLmNvbSJ9.c2lnbmF0dXJl";

    fn r() -> Redactor {
        Redactor::default()
    }

    fn hidden(s: &str) -> bool {
        s.contains("[hidden:")
    }

    #[test]
    fn secret_headers_are_hidden_and_jwt_claims_kept() {
        let r = r();
        let auth = r.header("Authorization", &format!("Bearer {JWT}"));
        assert!(auth.starts_with("Bearer [hidden:jwt:"), "{auth}");
        assert!(auth.contains("exp=1767225600") && auth.contains("iss=auth.example.com"));
        assert!(!auth.contains("sub"), "subject stays hidden: {auth}");
        assert!(!auth.contains(JWT));
        let cookie = r.header("Cookie", "sid=abc123; theme=dark");
        assert!(cookie.starts_with("sid=[hidden:cookie:") && cookie.contains("theme=[hidden:"));
        let set = r.header("Set-Cookie", "sid=abc123; Path=/; HttpOnly");
        assert!(set.starts_with("sid=[hidden:cookie:") && set.ends_with("; Path=/; HttpOnly"));
        assert!(hidden(&r.header("X-Api-Key", "k-123")));
        assert!(hidden(&r.header("X-Custom-Token", "abc")));
        assert_eq!(
            r.header("Content-Type", "application/json"),
            "application/json"
        );
        assert!(hidden(&r.header("X-User-Email", "dev@example.com")));
    }

    #[test]
    fn the_same_value_gets_the_same_placeholder() {
        let r = r();
        assert_eq!(r.header("X-Api-Key", "k-1"), r.header("X-Api-Key", "k-1"));
        assert_ne!(r.header("X-Api-Key", "k-1"), r.header("X-Api-Key", "k-2"));
    }

    #[test]
    fn json_bodies_hide_secret_and_personal_fields_and_patterns() {
        let r = r();
        let body = r#"{"user":{"email":"jane@example.com","phone_number":"0812345678","name":"Jane"},"password":"hunter2","refresh_token":"rt-1","card":"4111 1111 1111 1111","items":[{"sku":"A-1","qty":2}],"note":"contact jane@example.com","otp":123456}"#;
        let out = r.body(body, Some("application/json"));
        for secret in [
            "jane@example.com",
            "0812345678",
            "hunter2",
            "rt-1",
            "123456",
        ] {
            assert!(!out.contains(secret), "{secret} leaked: {out}");
        }
        assert!(
            out.contains("\"name\":\"Jane\""),
            "plain fields stay: {out}"
        );
        assert!(out.contains("\"sku\":\"A-1\""));
        assert!(out.contains("contact [hidden:email:"));
    }

    #[test]
    fn card_numbers_need_a_valid_checksum() {
        let r = r();
        assert!(hidden(&r.body("pay 4111111111111111 now", None)));
        assert!(!hidden(&r.body("order 4111111111111112 shipped", None)));
        assert!(!hidden(&r.body("id 1234567890", None)));
    }

    #[test]
    fn urls_hide_secret_query_values_and_logins() {
        let r = r();
        let out =
            r.url("https://user:pw@api.example.com/cb?code=abc&state=xyz&page=2&access_token=t");
        assert!(!out.contains("user:pw") && !out.contains("abc") && !out.contains("xyz"));
        assert!(out.contains("page=2") && out.contains("api.example.com/cb"));
        assert_eq!(
            r.url("http://localhost:3000/items?q=shoes"),
            "http://localhost:3000/items?q=shoes"
        );
    }

    #[test]
    fn form_and_text_bodies() {
        let r = r();
        let out = r.body(
            "username=jane&password=hunter2",
            Some("application/x-www-form-urlencoded"),
        );
        assert!(out.starts_with("username=jane&password=[hidden:"));
        let out = r.body(&format!("token is {JWT}."), Some("text/plain"));
        assert!(out.starts_with("token is [hidden:jwt:") && out.ends_with('.'));
    }

    #[test]
    fn placeholders_sent_back_become_the_real_values() {
        let r = r();
        let (shown, allowed) =
            Redactor::made_by(|| r.header("Authorization", &format!("Bearer {JWT}")));
        assert_eq!(r.restore(&shown, &allowed), format!("Bearer {JWT}"));
        let (body, allowed) = Redactor::made_by(|| r.body(r#"{"password":"hunter2","a":1}"#, None));
        assert_eq!(
            r.restore(&body, &allowed),
            r#"{"password":"hunter2","a":1}"#
        );
        assert_eq!(
            r.restore("[hidden:token:000000] stays", &allowed),
            "[hidden:token:000000] stays"
        );
    }

    #[test]
    fn a_placeholder_from_another_message_stays_a_placeholder() {
        let r = r();
        let other = r.header("X-Api-Key", "key-from-another-request");
        // A message whose own text quotes another placeholder does not unlock it.
        let (_, allowed) = Redactor::made_by(|| {
            r.header("X-Api-Key", "this-request");
            r.body(&format!("echo {other}"), None)
        });
        assert_eq!(r.restore(&other, &allowed), other);
    }

    #[test]
    fn switched_off_passes_everything() {
        let r = r();
        r.set_on(false);
        assert_eq!(r.header("Authorization", "Bearer x"), "Bearer x");
        assert_eq!(r.body(r#"{"password":"x"}"#, None), r#"{"password":"x"}"#);
    }
}

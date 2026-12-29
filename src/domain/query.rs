//! 日志页与连接页共用的查询匹配：空白分隔的包含/排除词、正则转义与错误文案。

use std::ops::Range;

use regex::{Regex, RegexBuilder};

fn search_tokens(query: &str) -> Vec<(String, bool)> {
    let chars: Vec<char> = query.chars().collect();
    let mut tokens = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        while at < chars.len() && chars[at].is_whitespace() {
            at += 1;
        }
        if at >= chars.len() {
            break;
        }
        let mut excluded = false;
        if chars[at] == '-' && at + 1 < chars.len() && !chars[at + 1].is_whitespace() {
            excluded = true;
            at += 1;
        }
        let mut term = String::new();
        if at < chars.len() && (chars[at] == '"' || chars[at] == '\'') {
            let quote = chars[at];
            at += 1;
            while at < chars.len() && chars[at] != quote {
                if chars[at] == '\\' && at + 1 < chars.len() {
                    at += 1;
                }
                term.push(chars[at]);
                at += 1;
            }
            if at < chars.len() && chars[at] == quote {
                at += 1;
            }
        } else {
            while at < chars.len() && !chars[at].is_whitespace() {
                term.push(chars[at]);
                at += 1;
            }
        }
        if !term.is_empty() {
            tokens.push((term, excluded));
        }
    }
    tokens
}

#[derive(Clone)]
struct QueryTerm {
    regex: Regex,
    excluded: bool,
}

/// A compiled search or exclusion filter shared by the log and connection
/// pages. Whitespace-separated terms all have to match; each term hits any of
/// the fields passed to [`Self::matches`]. Matching is case-insensitive.
#[derive(Clone)]
pub struct QueryMatcher {
    terms: Vec<QueryTerm>,
    error: Option<String>,
}

impl QueryMatcher {
    fn build(tokens: impl IntoIterator<Item = (String, bool)>, regex_mode: bool) -> Self {
        let mut terms = Vec::new();
        for (token, excluded) in tokens {
            let source = if regex_mode {
                token.clone()
            } else {
                regex::escape(&token)
            };
            match RegexBuilder::new(&source).case_insensitive(true).build() {
                Ok(regex) => terms.push(QueryTerm { regex, excluded }),
                Err(_) => {
                    return Self {
                        terms: Vec::new(),
                        error: Some(format!("“{token}”不是有效的正则表达式")),
                    };
                }
            }
        }
        Self {
            terms,
            error: None,
        }
    }

    /// The search box: plain terms unless regex mode is on, with `-term`
    /// meaning that a line must not contain it.
    pub fn search(query: &str, regex_mode: bool) -> Self {
        Self::build(search_tokens(query), regex_mode)
    }

    /// The exclusion rule always uses regex terms; all of them have to match
    /// before the row is hidden. An invalid regex leaves the matcher inactive.
    pub fn exclude(query: &str) -> Self {
        let tokens = query
            .split_whitespace()
            .map(|token| (token.to_owned(), false));
        Self::build(tokens, true)
    }

    /// Whether the matcher has at least one term and no invalid regex.
    pub fn active(&self) -> bool {
        self.error.is_none() && !self.terms.is_empty()
    }

    /// Whether every term hits at least one of `fields`; an excluded search
    /// term instead requires none of the fields to hit.
    pub fn matches(&self, fields: &[&str]) -> bool {
        self.terms.iter().all(|term| {
            let hit = fields.iter().any(|field| term.regex.is_match(field));
            if term.excluded { !hit } else { hit }
        })
    }

    /// Collects the byte ranges included terms match inside `field`, shifted
    /// by `offset` into the row's displayed text. Excluded terms are not
    /// highlighted because no visible line matches them.
    pub fn highlight(&self, field: &str, offset: usize, out: &mut Vec<Range<usize>>) {
        for term in &self.terms {
            if term.excluded {
                continue;
            }
            for found in term.regex.find_iter(field) {
                if found.end() > found.start() {
                    out.push(offset + found.start()..offset + found.end());
                }
            }
        }
    }

    /// 编译失败时的错误文案；成功时为 `None`。
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
}

/// The error shown beside the exclusion rule field, if its regex is invalid.
pub fn hide_rule_error(query: &str) -> Option<String> {
    QueryMatcher::exclude(query).error().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    // The glob import of `gpui` shadows the built-in `#[test]`.
    use core::prelude::v1::test;

    fn fields<'a>(
        time: &'a str,
        tag: &'a str,
        level: &'a str,
        payload: &'a str,
    ) -> Vec<&'a str> {
        let end = payload.find(char::is_whitespace).unwrap_or(payload.len());
        vec![time, tag, level, &payload[..end], payload]
    }

    #[test]
    fn search_terms_include_and_exclude() {
        let matcher = QueryMatcher::search("TCP -HK", false);
        assert!(matcher.active());
        assert!(matcher.matches(&fields(
            "13:00:00",
            "INFO",
            "info",
            "[TCP] concord --> 10.0.0.1:443",
        )));
        assert!(!matcher.matches(&fields(
            "13:00:00",
            "INFO",
            "info",
            "[TCP] HK 01 --> 10.0.0.1:443",
        )));
        let dns = QueryMatcher::search("DNS blog.me", false);
        assert!(dns.matches(&fields(
            "13:00:01",
            "INFO",
            "info",
            "[DNS] query blog.me A",
        )));
        assert!(!dns.matches(&fields(
            "13:00:01",
            "INFO",
            "info",
            "[DNS] query example.com A",
        )));
    }

    #[test]
    fn tokenizer_keeps_quotes_and_negation() {
        assert_eq!(
            search_tokens(r#"TCP -HK "blog me" -"gateway timeout""#),
            vec![
                ("TCP".into(), false),
                ("HK".into(), true),
                ("blog me".into(), false),
                ("gateway timeout".into(), true),
            ]
        );
    }

    #[test]
    fn invalid_regex_reports_error_and_deactivates() {
        let matcher = QueryMatcher::search("[", true);
        assert!(!matcher.active());
        assert!(matcher.error().is_some());
        assert!(hide_rule_error("[").is_some());
        assert!(hide_rule_error("404").is_none());
    }
}

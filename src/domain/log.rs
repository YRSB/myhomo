//! 日志行的文本模型：级别分桶、来源提取、行文本与过滤条件（页面与导出共用）。

use crate::backend::api::LogEntry;
use crate::domain::query::QueryMatcher;

/// A line of the kernel's log with the time it reached the app: the kernel
/// does not stamp its lines.
pub(crate) struct LogLine {
    pub id: u64,
    pub at: String,
    pub entry: LogEntry,
}

pub(crate) fn log_bucket(level: &str) -> &'static str {
    match level.to_ascii_lowercase().as_str() {
        "error" | "err" | "fatal" | "panic" => "error",
        "warning" | "warn" => "warning",
        "debug" | "trace" => "debug",
        _ => "info",
    }
}

pub(crate) fn log_tag(bucket: &str) -> &'static str {
    match bucket {
        "error" => "ERROR",
        "warning" => "WARN",
        "debug" => "DEBUG",
        _ => "INFO",
    }
}

pub(crate) fn log_source(payload: &str) -> &str {
    let end = payload.find(char::is_whitespace).unwrap_or(payload.len());
    &payload[..end]
}

/// The text a log row shows and copies: its time, level and message.
pub(crate) fn log_row_text(line: &LogLine) -> String {
    format!(
        "{}  {:<5}  {}",
        line.at,
        log_tag(log_bucket(&line.entry.level)),
        line.entry.payload
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LogFilterSpec {
    pub query: String,
    pub hide_query: String,
    pub regex: bool,
    pub hide_enabled: bool,
    pub level: &'static str,
    pub source: Option<String>,
}

pub(crate) struct LogFilter {
    spec: LogFilterSpec,
    include: QueryMatcher,
    exclude: QueryMatcher,
    exclude_active: bool,
}

impl LogFilter {
    pub(crate) fn new(spec: LogFilterSpec) -> Self {
        let include = QueryMatcher::search(&spec.query, spec.regex);
        let exclude = QueryMatcher::exclude(&spec.hide_query);
        let exclude_active = spec.hide_enabled
            && !spec.hide_query.trim().is_empty()
            && exclude.error().is_none();
        Self {
            spec,
            include,
            exclude,
            exclude_active,
        }
    }

    pub(crate) fn spec(&self) -> &LogFilterSpec {
        &self.spec
    }

    pub(crate) fn include(&self) -> QueryMatcher {
        self.include.clone()
    }

    pub(crate) fn matches(&self, line: &LogLine) -> bool {
        let bucket = log_bucket(&line.entry.level);
        if self.spec.level != "all" && bucket != self.spec.level {
            return false;
        }
        let source = log_source(&line.entry.payload);
        if let Some(wanted) = self.spec.source.as_deref()
            && source != wanted
        {
            return false;
        }
        let tag = log_tag(bucket);
        let fields = [
            line.at.as_str(),
            tag,
            line.entry.level.as_str(),
            source,
            line.entry.payload.as_str(),
        ];
        if self.include.active() && !self.include.matches(&fields) {
            return false;
        }
        if self.exclude_active && self.exclude.matches(&fields) {
            return false;
        }
        true
    }

    pub(crate) fn errors(&self) -> Vec<String> {
        let mut errors = Vec::new();
        if let Some(error) = self.include.error() {
            errors.push(format!("搜索：{error}"));
        }
        if self.spec.hide_enabled
            && let Some(error) = self.exclude.error()
        {
            errors.push(format!("排除规则：{error}"));
        }
        errors
    }
}

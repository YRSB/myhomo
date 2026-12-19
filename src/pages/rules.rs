use gpui_kit::{prelude::*, *};
use gpui_kit_material::prelude::*;

use crate::app::Myhomo;
use crate::backend::api::{RuleItem, RuleProvider};
use crate::backend::config::{ago_text, rfc3339_to_unix};
use crate::ui::*;

/// The most rules the list draws; the rest are found by searching.
const SHOWN: usize = 200;

/// A rule's type as configurations write it: `DomainSuffix` is
/// `DOMAIN-SUFFIX`, `IPCIDR6` is `IP-CIDR6`. The kernel's names are camel
/// case with its abbreviations whole, so they are read off a word list.
pub fn rule_kind(kind: &str) -> String {
    if kind == "GeoIP" {
        return "GEOIP".into();
    }
    if kind == "GeoSite" {
        return "GEOSITE".into();
    }
    const WORDS: [&str; 19] = [
        "Domain",
        "Suffix",
        "Keyword",
        "Regex",
        "Rule",
        "Set",
        "IP",
        "CIDR",
        "Src",
        "Dst",
        "In",
        "Port",
        "Process",
        "Path",
        "Logical",
        "Name",
        "Type",
        "Network",
        "Match",
    ];
    let mut rest = kind;
    let mut words: Vec<&str> = Vec::new();
    while !rest.is_empty() {
        let (word, tail) = WORDS
            .iter()
            .filter_map(|word| rest.strip_prefix(word).map(|tail| (*word, tail)))
            .max_by_key(|(word, _)| word.len())
            .map(|(word, tail)| {
                // A word of the list keeps its own lower-case tail: Rule
                // leaves none of Rules.
                let tail_len = tail
                    .bytes()
                    .take_while(|b| b.is_ascii_lowercase())
                    .count();
                let end = word.len() + tail_len;
                rest.split_at(end)
            })
            .unwrap_or_else(|| {
                // What is left of a name the list lacks: a capital with the
                // lower-case tail of its word, or a run of letters or digits
                // of one kind, or one other character.
                let chars: Vec<(usize, char)> = rest.char_indices().collect();
                let first = chars[0].1;
                let run = if first.is_ascii_uppercase() {
                    let caps = chars
                        .iter()
                        .take_while(|(_, c)| c.is_ascii_uppercase())
                        .count();
                    caps + chars[caps..]
                        .iter()
                        .take_while(|(_, c)| c.is_ascii_lowercase())
                        .count()
                } else if first.is_ascii_lowercase() {
                    chars
                        .iter()
                        .take_while(|(_, c)| c.is_ascii_lowercase())
                        .count()
                } else if first.is_ascii_digit() {
                    chars.iter().take_while(|(_, c)| c.is_ascii_digit()).count()
                } else {
                    0
                };
                let end = match chars.get(run.saturating_sub(1)) {
                    Some((at, c)) if run > 0 => at + c.len_utf8(),
                    _ => first.len_utf8(),
                };
                rest.split_at(end)
            });
        words.push(word);
        rest = tail;
    }
    let mut out = String::new();
    for (at, word) in words.iter().enumerate() {
        // A version digit stays with its word.
        if at > 0 && !word.starts_with(|c: char| c.is_ascii_digit()) {
            out.push('-');
        }
        out.push_str(&word.to_ascii_uppercase());
    }
    out
}

/// A rule as configurations write it: its type, and what it matches.
fn rule_text(rule: &RuleItem) -> String {
    let kind = rule_kind(&rule.kind);
    if rule.payload.is_empty() {
        kind
    } else if kind.is_empty() {
        rule.payload.clone()
    } else {
        format!("{kind},{}", rule.payload)
    }
}

/// Where a rule sends traffic, and how it has fared.
fn rule_line(rule: &RuleItem) -> String {
    let mut parts = Vec::new();
    if rule.extra.disabled {
        parts.push("已停用".to_owned());
    }
    parts.push(rule.proxy.clone());
    if rule.extra.hit_count > 0 {
        parts.push(format!("命中 {} 次", thousands(rule.extra.hit_count)));
    }
    parts.join(" · ")
}

/// What a rule set holds, and where it was last had: "Domain · YAML ·
/// 68,312 条 · 更新于 3 小时前".
fn provider_line(provider: &RuleProvider) -> String {
    let mut parts = vec![provider.behavior.clone()];
    match provider.format.as_str() {
        "YamlRule" => parts.push("YAML".into()),
        "TextRule" => parts.push("TEXT".into()),
        "MrsRule" => parts.push("MRS".into()),
        _ => {}
    }
    parts.push(format!("{} 条", thousands(provider.rule_count)));
    if provider.is_remote() {
        parts.push(match rfc3339_to_unix(&provider.updated_at) {
            Some(at) => format!("更新于 {}", ago_text(at)),
            None => "尚未更新".into(),
        });
    } else if provider.vehicle_type == "Inline" {
        parts.push("随配置内置".into());
    } else {
        parts.push("本地文件".into());
    }
    parts.join(" · ")
}

impl Myhomo {
    pub(crate) fn page_rules(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let body = self.rules_body(cx);
        let query = self.rules_query.read(cx).value();
        let search = SearchField::new(&self.rules_query)
            .id("rules-search")
            .density(SearchFieldDensity::Dense)
            .leading(icon("search", 20., ColorRole::ON_SURFACE_VARIANT))
            .when(!query.is_empty(), |field| {
                field.trailing(
                    IconButton::new("clear-rules-search", symbol("close", false), "清除搜索")
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.rules_query
                                .update(cx, |input, cx| input.set_value("", window, cx));
                        })),
                )
            });
        let running = self.kernel_running;
        let updating = self.rule_set_updating.is_some();
        let remote = self
            .rule_providers
            .iter()
            .filter(|provider| provider.is_remote())
            .count();
        let actions = vec![
            div()
                .w(rem(300.))
                .max_w_full()
                .child(search)
                .into_any_element(),
            material_button("update-rule-sets", ButtonVariant::Tonal)
                .button_size(ButtonSize::Small)
                .icon(icon("cloud_sync", 18., ColorRole::PRIMARY))
                .label("更新规则集")
                .loading(updating, "更新中")
                .disabled(!running || updating || remote == 0)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.update_rule_sets(cx);
                }))
                .into_any_element(),
            MaterialTooltip::plain("refresh-rules-tip", "刷新规则")
                .trigger(
                    IconButton::new("refresh-rules", symbol("refresh", false), "刷新规则")
                        .disabled(!running)
                        .on_click(click_action(cx, |this| this.refresh_rules())),
                )
                .into_any_element(),
        ];
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(page_header("规则", is_scrolled(&self.scrolls.rules), actions))
            .child(page_body(&self.scrolls.rules, body))
            .into_any_element()
    }

    fn rules_body(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut els = vec![lede(
            "查看当前生效的分流规则；关闭某条规则的开关可临时停用它，重载配置后恢复。",
        )
        .into_any_element()];
        if !self.kernel_running {
            els.push(
                empty("rule", "规则尚未加载", "启动内核后，这里会列出当前生效的分流规则。")
                    .into_any_element(),
            );
            return els;
        }
        if !self.rules_loaded {
            els.push(
                empty("progress_activity", "正在加载规则", "正在向内核读取生效的规则。")
                    .into_any_element(),
            );
            return els;
        }
        let query = self.rules_query.read(cx).value().to_lowercase();
        let total = self.rules.len();
        let filtered: Vec<&RuleItem> = self
            .rules
            .iter()
            .filter(|r| {
                query.is_empty()
                    || r.payload.to_lowercase().contains(&query)
                    || r.kind.to_lowercase().contains(&query)
                    || r.proxy.to_lowercase().contains(&query)
            })
            .collect();

        // The rule sets the rules draw on, each with what it holds. Remote
        // ones are fetched again on request; one at a time.
        let providers: Vec<&RuleProvider> = self
            .rule_providers
            .iter()
            .filter(|provider| query.is_empty() || provider.name.to_lowercase().contains(&query))
            .collect();
        if !providers.is_empty() {
            let count = providers.len();
            let updating = self.rule_set_updating.as_deref();
            let running = self.kernel_running;
            let rows = providers
                .iter()
                .enumerate()
                .map(|(i, provider)| {
                    let remote = provider.is_remote();
                    // From the network or from a file: the sky's blue, a
                    // folder's amber.
                    let tint = if remote { Tint::Blue } else { Tint::Amber };
                    let leading = tinted_icon(
                        symbol(if remote { "cloud" } else { "folder_open" }, false),
                        tint,
                        rem(40.),
                    )
                    .into_any_element();
                    let mut trailing = Vec::new();
                    if remote {
                        let name = provider.name.clone();
                        trailing.push(
                            material_button(("update-rule-set", i), ButtonVariant::Tonal)
                                .button_size(ButtonSize::Small)
                                .icon(icon("sync", 16., ColorRole::PRIMARY))
                                .label("更新")
                                .loading(updating == Some(provider.name.as_str()), "更新中")
                                .disabled(!running || updating.is_some())
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.update_rule_set(&name, cx);
                                }))
                                .into_any_element(),
                        );
                    }
                    list_row(
                        (i, count),
                        Some(leading),
                        list_text(
                            provider.name.clone(),
                            Some(provider_line(provider).into()),
                        )
                        .into_any_element(),
                        trailing,
                    )
                    .into_any_element()
                })
                .collect();
            els.push(
                subheaded(
                    list_subheader("rule-sets-heading", format!("规则集 · {count} 个")),
                    segment_rows(rows),
                )
                .into_any_element(),
            );
        }

        let heading = if query.is_empty() {
            format!("规则 · 共 {total} 条")
        } else {
            format!("规则 · 匹配 {} / {total} 条", filtered.len())
        };
        els.push(list_subheader("rules-heading", heading).into_any_element());
        if filtered.is_empty() {
            els.push(
                empty("search_off", "没有匹配的规则", "换个关键词，或清除搜索。")
                    .into_any_element(),
            );
            return els;
        }
        // Only the switch at the end of a rule acts: the row itself is text,
        // so a click that merely lands on it or selects it changes nothing.
        // The rows are the kit's two-line segmented rows drawn here so the
        // trailing slot can hold a switch of its own.
        let shown = filtered.len().min(SHOWN);
        let rows = filtered
            .iter()
            .take(SHOWN)
            .enumerate()
            .map(|(at, rule)| {
                let index = rule.index;
                let text = rule_text(rule);
                list_row(
                    (at, shown),
                    Some(monogram((index + 1).to_string()).into_any_element()),
                    list_text(text.clone(), Some(rule_line(rule).into())).into_any_element(),
                    vec![
                        MaterialSwitch::new(("rule-switch", index), text)
                            .checked(!rule.extra.disabled)
                            .on_change(cx.listener(move |this, on: &bool, _, cx| {
                                this.set_rule_disabled(index, !*on, cx);
                            }))
                            .into_any_element(),
                    ],
                )
                .into_any_element()
            })
            .collect();
        els.push(segment_rows(rows).into_any_element());
        if filtered.len() > SHOWN {
            els.push(
                footnote(format!(
                    "仅显示前 {SHOWN} 条（共 {} 条匹配），可用搜索缩小范围。",
                    filtered.len()
                ))
                .into_any_element(),
            );
        }
        els
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // The glob import of `gpui` shadows the built-in `#[test]`.
    use core::prelude::v1::test;

    #[test]
    fn rule_kinds_read_as_configurations_write_them() {
        for (given, written) in [
            ("Match", "MATCH"),
            ("DomainSuffix", "DOMAIN-SUFFIX"),
            ("DomainKeyword", "DOMAIN-KEYWORD"),
            ("RuleSet", "RULE-SET"),
            ("IPCIDR", "IP-CIDR"),
            ("IPCIDR6", "IP-CIDR6"),
            ("SrcIPCIDR", "SRC-IP-CIDR"),
            ("GeoIP", "GEOIP"),
            ("GeoSite", "GEOSITE"),
            ("DstPort", "DST-PORT"),
            ("ProcessPath", "PROCESS-PATH"),
            ("LogicalAND", "LOGICAL-AND"),
            ("SubRules", "SUB-RULES"),
        ] {
            assert_eq!(rule_kind(given), written, "{given}");
        }
    }

    #[test]
    fn kernel_times_are_read_to_unix_seconds() {
        assert_eq!(rfc3339_to_unix("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(rfc3339_to_unix("2026-12-19T08:01:02Z"), Some(1_797_667_262));
        assert_eq!(
            rfc3339_to_unix("2026-12-19T16:01:02.123456789+08:00"),
            Some(1_797_667_262)
        );
        assert_eq!(rfc3339_to_unix("2026-12-31T23:59:59Z"), Some(1_798_761_599));
        // Never updated: Go's zero time is before the epoch.
        assert_eq!(rfc3339_to_unix("0001-01-01T00:00:00Z"), None);
        assert_eq!(rfc3339_to_unix(""), None);
        assert_eq!(rfc3339_to_unix("yesterday"), None);
    }

    #[test]
    fn thousands_are_set_off() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(68_312), "68,312");
        assert_eq!(thousands(1_234_567), "1,234,567");
    }
}

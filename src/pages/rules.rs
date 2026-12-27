use gpui_kit::{prelude::*, *};
use gpui_kit_material::prelude::*;

use crate::app::Myhomo;
use crate::backend::api::RuleItem;
use crate::ui::*;

const MAX_SHOWN_RULES: usize = 200;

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
                let tail_len = tail
                    .bytes()
                    .take_while(|b| b.is_ascii_lowercase())
                    .count();
                let end = word.len() + tail_len;
                rest.split_at(end)
            })
            .unwrap_or_else(|| {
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
        if at > 0 && !word.starts_with(|c: char| c.is_ascii_digit()) {
            out.push('-');
        }
        out.push_str(&word.to_ascii_uppercase());
    }
    out
}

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

impl Myhomo {
    fn rules_providers_tab(&self) -> bool {
        self.kernel_running
            && self.rules_loaded
            && self.rules_providers_open
            && !self.rule_providers.is_empty()
    }

    pub(crate) fn page_rules(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let body = self.rules_body(cx);
        let running = self.kernel_running;
        let providers_tab = self.rules_providers_tab();
        let active_query = if providers_tab {
            &self.rule_providers_query
        } else {
            &self.rules_query
        };
        let (search_id, menu_id, clear_id) = if providers_tab {
            (
                "rule-providers-search",
                "input-menu-rule-providers-search",
                "clear-rule-providers-search",
            )
        } else {
            ("rules-search", "input-menu-rules-search", "clear-rules-search")
        };
        let query = active_query.read(cx).value();
        let search = SearchField::new(active_query)
            .id(search_id)
            .density(SearchFieldDensity::Dense)
            .leading(icon("search", 20., ColorRole::ON_SURFACE_VARIANT))
            .when(!query.is_empty(), |field| {
                field.trailing(
                    IconButton::new(clear_id, symbol("close", false), "清除搜索").on_click(
                        cx.listener(move |this, _: &ClickEvent, window, cx| {
                            if providers_tab {
                                this.rule_providers_query
                                    .update(cx, |input, cx| input.set_value("", window, cx));
                            } else {
                                this.rules_query
                                    .update(cx, |input, cx| input.set_value("", window, cx));
                            }
                        }),
                    ),
                )
            });
        let handle = if providers_tab {
            &self.scrolls.rules_providers
        } else {
            &self.scrolls.rules
        };
        let mut actions = vec![MaterialTooltip::plain("refresh-rules-tip", "刷新规则")
            .trigger(
                IconButton::new("refresh-rules", symbol("refresh", false), "刷新规则")
                    .disabled(!running)
                    .on_click(click_action(cx, move |this| {
                        this.refresh_rules();
                        if providers_tab {
                            this.refresh_rule_providers();
                        }
                    })),
            )
            .into_any_element()];
        actions.insert(
            0,
            div()
                .w(rem(300.))
                .max_w_full()
                .child(input_context_menu(menu_id, active_query.clone(), search))
                .into_any_element(),
        );
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(page_header("规则", is_scrolled(handle), actions))
            .child(page_body(handle, body))
            .into_any_element()
    }

    fn rules_body(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut els: Vec<AnyElement> = Vec::new();
        if !self.kernel_running {
            els.push(
                empty("rule", "规则尚未加载", "启动内核后可用。")
                    .into_any_element(),
            );
            return els;
        }
        if !self.rules_loaded {
            els.push(
                empty("progress_activity", "正在加载规则", "正在读取…")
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

        if !self.rule_providers.is_empty() {
            let providers_tab = self.rules_providers_tab();
            let selector = ConnectedButtonGroup::new("rules-view", "规则视图")
                .options([
                    ("rules", "规则".to_string()),
                    ("providers", "提供者".to_string()),
                ])
                .button_size(ButtonSize::Small)
                .selected(if providers_tab { "providers" } else { "rules" })
                .on_change(cx.listener(|this, value: &SharedString, _, cx| {
                    this.rules_providers_open = value.as_ref() == "providers";
                    cx.notify();
                }));
            let row = div()
                .flex()
                .items_center()
                .gap(rem(8.))
                .child(selector)
                .when(!query.is_empty() && !providers_tab, |row| {
                    row.child(footnote(format!(
                        "匹配 {} / {total} 条",
                        filtered.len()
                    )))
                });
            els.push(row.into_any_element());
            if providers_tab {
                els.push(self.rule_providers_section(cx));
                return els;
            }
        } else {
            let heading = if query.is_empty() {
                format!("规则 · 共 {total} 条")
            } else {
                format!("规则 · 匹配 {} / {total} 条", filtered.len())
            };
            els.push(list_subheader("rules-heading", heading).into_any_element());
        }
        if filtered.is_empty() {
            els.push(
                empty("search_off", "没有匹配的规则", "")
                    .into_any_element(),
            );
            return els;
        }
        // Only the switch at the end of a rule acts: the row itself is text,
        // so a click that merely lands on it or selects it changes nothing.
        // The rows are the kit's two-line segmented rows drawn here so the
        // trailing slot can hold a switch of its own.
        let shown = filtered.len().min(MAX_SHOWN_RULES);
        let rows = filtered
            .iter()
            .take(MAX_SHOWN_RULES)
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
                            .icons(SwitchIcons::Both)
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
        if filtered.len() > MAX_SHOWN_RULES {
            els.push(
                footnote(format!(
                    "仅显示前 {MAX_SHOWN_RULES} 条（共 {} 条匹配）。",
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
    use crate::backend::config::rfc3339_to_unix;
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

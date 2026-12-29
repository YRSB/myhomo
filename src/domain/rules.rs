//! 生效分流规则计数：启用的普通规则各计 1，规则集引用按提供者条目数，
//! GeoSite 规则按本地 GeoSite.dat 分类条目数。

use std::collections::HashMap;

use crate::backend::api::{RuleItem, RuleProvider};

/// 生效的分流规则总数：启用的普通规则各计 1；启用的规则集引用按规则集内部条目数
/// 计入；启用的 GeoSite 规则按本地 GeoSite.dat 中对应分类的条目数计入。
/// 停用的规则不计入；引用了不存在的提供者或分类时按 1 计。
pub fn effective_rule_count(
    rules: &[RuleItem],
    providers: &[RuleProvider],
    geosite: &HashMap<String, u64>,
) -> u64 {
    rules
        .iter()
        .filter(|r| !r.extra.disabled)
        .map(|r| {
            if r.kind == "RuleSet" {
                providers
                    .iter()
                    .find(|p| p.name == r.payload)
                    .map(|p| p.rule_count)
                    .unwrap_or(1)
            } else if r.kind == "GeoSite" {
                geosite
                    .get(&r.payload.trim().to_uppercase())
                    .copied()
                    .unwrap_or(1)
            } else {
                1
            }
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::api::RuleExtra;
    // The glob import of `gpui` shadows the built-in `#[test]`.
    use core::prelude::v1::test;

    fn rule(kind: &str, payload: &str, disabled: bool) -> RuleItem {
        RuleItem {
            kind: kind.to_string(),
            payload: payload.to_string(),
            extra: RuleExtra {
                disabled,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn effective_rules_expand_rulesets_and_skip_disabled() {
        let rules = vec![
            rule("Domain", "example.com", false),
            rule("RuleSet", "reject_domainset", false),
            rule("MATCH", "", false),
            rule("Domain", "off.example.com", true),
            rule("RuleSet", "reject_domainset", true),
        ];
        let providers = vec![RuleProvider {
            name: "reject_domainset".to_string(),
            rule_count: 152_683,
            ..Default::default()
        }];
        let no_geo = HashMap::new();
        assert_eq!(effective_rule_count(&rules, &providers, &no_geo), 152_685);
        assert_eq!(
            effective_rule_count(&[rule("RuleSet", "missing", false)], &[], &no_geo),
            1
        );
        assert_eq!(effective_rule_count(&[], &[], &no_geo), 0);
        let geosite = HashMap::from([("CN".to_string(), 100)]);
        let geo_rules = vec![
            rule("GeoSite", "cn", false),
            rule("GeoSite", "unknown", false),
            rule("GeoSite", "CN", true),
        ];
        assert_eq!(effective_rule_count(&geo_rules, &[], &geosite), 101);
    }
}

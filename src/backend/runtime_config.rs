//! 订阅 YAML 与设置合并生成 Concord 运行配置，以及运行配置里代理组的声明顺序。

use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};

use rand::RngCore;
use yaml_serde::{Mapping, Value};

use super::config::{
    DnsOverrideKey, InterfaceNameMode, PRIVATE_ROUTE_ADDRESSES, Settings, TunCongestionController,
    parse_hosts_entries, parse_policy_entries, split_list,
};
use super::profile::Profile;

const DROP_KEYS: &[&str] = &[
    "port",
    "socks-port",
    "redir-port",
    "tproxy-port",
    "mixed-port",
    "external-controller",
    "external-controller-tls",
    "external-controller-unix",
    "external-controller-pipe",
    "external-ui",
    "external-ui-url",
    "external-ui-name",
    "external-doh-server",
    "secret",
    "allow-lan",
    "bind-address",
    "mode",
    "log-level",
    "ipv6",
    "tun",
    "profile",
    "listeners",
    "external-controller-cors",
    "tunnels",
    "ss-config",
    "vmess-config",
    "tuic-server",
    "iptables",
    "ntp",
];

fn set_dns_list(dns_map: &mut Mapping, key: &str, value: &str) {
    let items = split_list(value);
    if !items.is_empty() {
        dns_map.insert(
            key.into(),
            Value::Sequence(items.into_iter().map(Value::from).collect()),
        );
    }
}

/// 把选中的 DNS 覆写项合并进订阅原有的 `dns` 段，未选中的项保留订阅原值。
fn apply_dns_overrides(map: &mut Mapping, settings: &Settings) -> Result<(), String> {
    if settings.dns_override_keys.is_empty() {
        return Ok(());
    }
    let mut dns_map = map
        .get("dns")
        .and_then(Value::as_mapping)
        .cloned()
        .unwrap_or_default();
    dns_map.insert("enable".into(), Value::from(true));
    let mut fallback_filter = dns_map
        .get("fallback-filter")
        .and_then(Value::as_mapping)
        .cloned()
        .unwrap_or_default();
    let mut fallback_filter_touched = false;
    for key in &settings.dns_override_keys {
        match key {
            DnsOverrideKey::EnhancedMode => {
                dns_map.insert(
                    "enhanced-mode".into(),
                    Value::from(settings.dns_enhanced_mode.as_str()),
                );
            }
            DnsOverrideKey::FakeIpFilterMode => {
                dns_map.insert(
                    "fake-ip-filter-mode".into(),
                    Value::from(settings.dns_fake_ip_filter_mode.as_str()),
                );
            }
            DnsOverrideKey::CacheAlgorithm => {
                dns_map.insert(
                    "cache-algorithm".into(),
                    Value::from(settings.dns_cache_algorithm.as_str()),
                );
            }
            DnsOverrideKey::UseHosts => {
                dns_map.insert("use-hosts".into(), Value::from(settings.dns_use_hosts));
            }
            DnsOverrideKey::UseSystemHosts => {
                dns_map.insert(
                    "use-system-hosts".into(),
                    Value::from(settings.dns_use_system_hosts),
                );
            }
            DnsOverrideKey::RespectRules => {
                dns_map.insert(
                    "respect-rules".into(),
                    Value::from(settings.dns_respect_rules),
                );
            }
            DnsOverrideKey::PreferH3 => {
                dns_map.insert("prefer-h3".into(), Value::from(settings.dns_prefer_h3));
            }
            DnsOverrideKey::FallbackFilterGeoip => {
                fallback_filter.insert(
                    "geoip".into(),
                    Value::from(settings.dns_fallback_filter_geoip),
                );
                fallback_filter_touched = true;
            }
            DnsOverrideKey::Nameserver => {
                set_dns_list(&mut dns_map, "nameserver", &settings.dns_nameserver);
            }
            DnsOverrideKey::Fallback => {
                set_dns_list(&mut dns_map, "fallback", &settings.dns_fallback);
            }
            DnsOverrideKey::ProxyServerNameserver => {
                set_dns_list(
                    &mut dns_map,
                    "proxy-server-nameserver",
                    &settings.dns_proxy_server_nameserver,
                );
            }
            DnsOverrideKey::FakeIpRange => {
                let range = settings.dns_fake_ip_range.trim();
                if !range.is_empty() {
                    dns_map.insert("fake-ip-range".into(), Value::from(range));
                }
            }
            DnsOverrideKey::FakeIpRange6 => {
                let range6 = settings.dns_fake_ip_range6.trim();
                if !range6.is_empty() {
                    dns_map.insert("fake-ip-range6".into(), Value::from(range6));
                }
            }
            DnsOverrideKey::FakeIpFilter => {
                set_dns_list(&mut dns_map, "fake-ip-filter", &settings.dns_fake_ip_filter);
            }
            DnsOverrideKey::DefaultNameserver => {
                set_dns_list(
                    &mut dns_map,
                    "default-nameserver",
                    &settings.dns_default_nameserver,
                );
            }
            DnsOverrideKey::NameserverPolicy => {
                let policy = parse_policy_entries(&settings.dns_nameserver_policy)
                    .map_err(|e| format!("nameserver-policy 格式错误：{e}"))?;
                if !policy.is_empty() {
                    let mut policy_map = Mapping::new();
                    for (domain, server) in policy {
                        policy_map.insert(domain.into(), Value::from(server));
                    }
                    dns_map.insert("nameserver-policy".into(), Value::Mapping(policy_map));
                }
            }
            DnsOverrideKey::FakeIpTtl => {
                dns_map.insert("fake-ip-ttl".into(), Value::from(settings.dns_fake_ip_ttl));
            }
            DnsOverrideKey::CacheMaxSize => {
                dns_map.insert(
                    "cache-max-size".into(),
                    Value::from(settings.dns_cache_max_size),
                );
            }
            DnsOverrideKey::Ipv6Timeout => {
                dns_map.insert(
                    "ipv6-timeout".into(),
                    Value::from(settings.dns_ipv6_timeout),
                );
            }
            DnsOverrideKey::FallbackFilterGeoipCode => {
                let code = settings.dns_fallback_filter_geoip_code.trim();
                if !code.is_empty() {
                    fallback_filter.insert("geoip-code".into(), Value::from(code));
                    fallback_filter_touched = true;
                }
            }
            DnsOverrideKey::FallbackFilterGeosite => {
                let items = split_list(&settings.dns_fallback_filter_geosite);
                if !items.is_empty() {
                    fallback_filter.insert(
                        "geosite".into(),
                        Value::Sequence(items.into_iter().map(Value::from).collect()),
                    );
                    fallback_filter_touched = true;
                }
            }
            DnsOverrideKey::FallbackFilterIpcidr => {
                let items = split_list(&settings.dns_fallback_filter_ipcidr);
                if !items.is_empty() {
                    fallback_filter.insert(
                        "ipcidr".into(),
                        Value::Sequence(items.into_iter().map(Value::from).collect()),
                    );
                    fallback_filter_touched = true;
                }
            }
            DnsOverrideKey::FallbackFilterDomain => {
                let items = split_list(&settings.dns_fallback_filter_domain);
                if !items.is_empty() {
                    fallback_filter.insert(
                        "domain".into(),
                        Value::Sequence(items.into_iter().map(Value::from).collect()),
                    );
                    fallback_filter_touched = true;
                }
            }
        }
    }
    if fallback_filter_touched {
        dns_map.insert("fallback-filter".into(), Value::Mapping(fallback_filter));
    }
    map.insert("dns".into(), Value::Mapping(dns_map));
    Ok(())
}

/// 内核控制接口（external-controller）的运行端点。外部控制开启时取自用户设置；
/// 关闭时由应用为本次内核会话随机生成，仅 myhomo 内部使用。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ControlEndpoint {
    pub port: u16,
    pub secret: String,
}

impl ControlEndpoint {
    /// 按设置决定本次内核会话的控制端点：外部控制开启时使用用户配置的端口与密钥，
    /// 关闭时随机生成回环端口与密钥，外部程序无法凭默认端口或默认密钥控制内核。
    pub fn for_settings(settings: &Settings) -> Self {
        if settings.external_control {
            return Self {
                port: settings.controller_port,
                secret: settings.secret.clone(),
            };
        }
        Self {
            port: ephemeral_loopback_port(settings.mixed_port),
            secret: random_secret(),
        }
    }
}

/// 32 位十六进制随机密钥（128 位熵）。
fn random_secret() -> String {
    let mut bytes = [0u8; 16];
    rand::rng().fill_bytes(&mut bytes);
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// 让系统分配一个当前空闲的回环端口，避开混合代理端口。
fn ephemeral_loopback_port(avoid: u16) -> u16 {
    for _ in 0..16 {
        let Ok(listener) = TcpListener::bind(("127.0.0.1", 0)) else {
            continue;
        };
        let Ok(address) = listener.local_addr() else {
            continue;
        };
        let port = address.port();
        if port >= 1024 && port != avoid {
            return port;
        }
    }
    let mut bytes = [0u8; 2];
    rand::rng().fill_bytes(&mut bytes);
    let port = 49_152 + (u16::from_le_bytes(bytes) % 16_383);
    if port == avoid { port + 1 } else { port }
}

/// 将订阅 YAML 与应用的端口、控制接口、模式等设置合并生成 Concord 运行配置。
/// 订阅自带的 port/external-controller 等键会被移除，防止额外暴露监听端口。
pub fn write_runtime_config(
    data_dir: &Path,
    settings: &Settings,
    profile: Option<&Profile>,
    control: &ControlEndpoint,
) -> Result<PathBuf, String> {
    let mut map = Mapping::new();
    if let Some(profile) = profile {
        let path = profile.yaml_path(data_dir);
        let text = fs::read_to_string(&path).map_err(|e| format!("读取订阅文件失败：{e}"))?;
        match yaml_serde::from_str::<Value>(&text) {
            Ok(Value::Mapping(existing)) => map = existing,
            Ok(_) => {}
            Err(e) => return Err(format!("订阅配置不是有效的 YAML：{e}")),
        }
    }
    map.retain(|k, _| !matches!(k.as_str(), Some(key) if DROP_KEYS.contains(&key)));

    let mode = match settings.mode.as_str() {
        "global" | "direct" => settings.mode.as_str(),
        _ => "rule",
    };
    map.insert("mixed-port".into(), Value::from(settings.mixed_port));
    map.insert("allow-lan".into(), Value::from(settings.allow_lan));
    map.insert(
        "bind-address".into(),
        Value::from(if settings.allow_lan { "*" } else { "127.0.0.1" }),
    );
    map.insert("mode".into(), Value::from(mode));
    let user_agent = settings.user_agent.trim();
    if !user_agent.is_empty() {
        map.insert("global-ua".into(), Value::from(user_agent));
    }
    match settings.interface_name_mode {
        InterfaceNameMode::Clear => {
            map.insert("interface-name".into(), Value::from(""));
        }
        InterfaceNameMode::Follow => {}
        InterfaceNameMode::Custom => {
            let name = settings.interface_name.trim();
            map.insert("interface-name".into(), Value::from(name));
        }
    }
    map.insert("log-level".into(), Value::from(settings.log_level.as_str()));
    map.insert("ipv6".into(), Value::from(settings.ipv6));
    map.insert(
        "external-controller".into(),
        Value::from(format!("127.0.0.1:{}", control.port)),
    );
    map.insert("secret".into(), Value::from(control.secret.as_str()));
    map.insert("unified-delay".into(), Value::from(settings.unified_delay));
    map.insert("tcp-concurrent".into(), Value::from(settings.tcp_concurrent));
    map.insert(
        "find-process-mode".into(),
        Value::from(settings.find_process_mode.as_str()),
    );

    let mut profile_map = map
        .get("profile")
        .and_then(Value::as_mapping)
        .cloned()
        .unwrap_or_default();
    profile_map.insert("store-selected".into(), Value::from(true));
    profile_map.insert("store-fake-ip".into(), Value::from(true));
    map.insert("profile".into(), Value::Mapping(profile_map));

    // 地理数据由应用统一下载（见 backend::geo），内核只读本地文件；
    // geox-url 仍下发用户地址，文件缺失时内核回退下载也走同一地址。
    let mut geox_url = Mapping::new();
    for kind in super::geo::GeoKind::ALL {
        geox_url.insert(
            kind.as_str().into(),
            Value::from(settings.geo_data.get(kind).url_or_default(kind)),
        );
    }
    map.insert("geox-url".into(), Value::Mapping(geox_url));
    map.insert("geo-auto-update".into(), Value::from(false));

    apply_dns_overrides(&mut map, settings)?;

    let mut tun_map = Mapping::new();
    tun_map.insert("enable".into(), Value::from(settings.tun));
    if settings.tun {
        tun_map.insert("auto-route".into(), Value::from(true));
        tun_map.insert("auto-detect-interface".into(), Value::from(true));
        let hijack = split_list(&settings.tun_dns_hijack);
        let hijack = if hijack.is_empty() {
            vec!["any:53".to_string()]
        } else {
            hijack
        };
        tun_map.insert(
            "dns-hijack".into(),
            Value::Sequence(hijack.into_iter().map(Value::from).collect()),
        );
        tun_map.insert("mtu".into(), Value::from(settings.tun_mtu.clamp(1280, 65535)));
        tun_map.insert("strict-route".into(), Value::from(settings.tun_strict_route));
        tun_map.insert(
            "udp-timeout".into(),
            Value::from(settings.tun_udp_timeout.clamp(1, 86_400)),
        );
        let route = split_list(&settings.tun_route_address);
        if !route.is_empty() {
            tun_map.insert(
                "route-address".into(),
                Value::Sequence(route.into_iter().map(Value::from).collect()),
            );
        }
        let mut exclude = split_list(&settings.tun_route_exclude_address);
        if settings.tun_bypass_private_route {
            for cidr in PRIVATE_ROUTE_ADDRESSES {
                if !exclude.iter().any(|item| item == cidr) {
                    exclude.push(cidr.to_string());
                }
            }
        }
        if !exclude.is_empty() {
            tun_map.insert(
                "route-exclude-address".into(),
                Value::Sequence(exclude.into_iter().map(Value::from).collect()),
            );
        }
        if settings.tun_congestion_controller != TunCongestionController::Cubic {
            tun_map.insert(
                "congestion-controller".into(),
                Value::from(settings.tun_congestion_controller.as_str()),
            );
        }
        if settings.tun_disable_icmp_forwarding {
            tun_map.insert("disable-icmp-forwarding".into(), Value::from(true));
        }
        // Concord 的 TUN 不提供 gvisor/mips 选择，固定使用 sing-tun；开启 TUN 时
        // 若订阅没有可用 DNS，则补一份 fake-ip 基线，避免系统 DNS 查询落到本地失败。
        let mut dns_map = map
            .get("dns")
            .and_then(Value::as_mapping)
            .cloned()
            .unwrap_or_default();
        dns_map.insert("enable".into(), Value::from(true));
        if !dns_map.contains_key("enhanced-mode") {
            dns_map.insert("enhanced-mode".into(), Value::from("fake-ip"));
        }
        if !dns_map.contains_key("fake-ip-range") {
            dns_map.insert("fake-ip-range".into(), Value::from("198.18.0.1/16"));
        }
        if !dns_map.contains_key("nameserver") {
            dns_map.insert(
                "nameserver".into(),
                Value::Sequence(vec![
                    Value::from("223.5.5.5"),
                    Value::from("119.29.29.29"),
                ]),
            );
        }
        map.insert("dns".into(), Value::Mapping(dns_map));
    }
    map.insert("tun".into(), Value::Mapping(tun_map));

    if settings.append_system_dns {
        let mut dns_map = map
            .get("dns")
            .and_then(Value::as_mapping)
            .cloned()
            .unwrap_or_default();
        if dns_map.get("enable").and_then(Value::as_bool) == Some(true) {
            let mut nameservers = dns_map
                .get("nameserver")
                .and_then(Value::as_sequence)
                .cloned()
                .unwrap_or_default();
            if !nameservers
                .iter()
                .any(|item| item.as_str() == Some("system://"))
            {
                nameservers.push(Value::from("system://"));
            }
            dns_map.insert("nameserver".into(), Value::Sequence(nameservers));
            map.insert("dns".into(), Value::Mapping(dns_map));
        }
    }

    let hosts = parse_hosts_entries(&settings.hosts)
        .map_err(|e| format!("Hosts 格式错误：{e}"))?;
    if !hosts.is_empty() {
        let mut hosts_map = map
            .get("hosts")
            .and_then(Value::as_mapping)
            .cloned()
            .unwrap_or_default();
        for (domain, address) in hosts {
            hosts_map.insert(domain.into(), Value::from(address));
        }
        map.insert("hosts".into(), Value::Mapping(hosts_map));
    }

    let has_rules = map
        .get("rules")
        .and_then(Value::as_sequence)
        .map(|rules| !rules.is_empty())
        .unwrap_or(false);
    if !has_rules {
        map.insert(
            "rules".into(),
            Value::Sequence(vec![Value::from("MATCH,DIRECT")]),
        );
    }

    let yaml = yaml_serde::to_string(&Value::Mapping(map))
        .map_err(|e| format!("序列化运行配置失败：{e}"))?;
    let text = format!("# 由 myhomo 自动生成，修改会在下次生成时被覆盖。\n{yaml}");
    fs::create_dir_all(data_dir).map_err(|e| format!("创建数据目录失败：{e}"))?;
    let path = data_dir.join("runtime.yaml");
    fs::write(&path, text).map_err(|e| format!("写入运行配置失败：{e}"))?;
    Ok(path)
}

/// 读取运行配置里 `proxy-groups` 的声明顺序；内核 API 不排序，按订阅声明展示。
pub fn proxy_group_order(data_dir: &Path) -> Vec<String> {
    let path = data_dir.join("runtime.yaml");
    fs::read_to_string(&path)
        .ok()
        .and_then(|text| yaml_serde::from_str::<Value>(&text).ok())
        .and_then(|value| {
            let groups = value.get("proxy-groups")?.as_sequence()?;
            Some(
                groups
                    .iter()
                    .filter_map(|group| {
                        group
                            .get("name")
                            .and_then(|name| name.as_str())
                            .map(str::to_owned)
                    })
                    .collect(),
            )
        })
        .unwrap_or_default()
}
